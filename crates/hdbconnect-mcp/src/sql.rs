//! Guard rails for SQL received from tool calls.
//!
//! Every check works on the same token stream, so that text inside literals, quoted
//! identifiers and comments is never mistaken for a keyword.

use std::iter::Peekable;
use std::str::Chars;

use crate::Error;
use crate::config::DmlOperation;

/// Keywords that indicate write operations.
const WRITE_KEYWORDS: &[&str] = &[
    "INSERT", "UPDATE", "DELETE", "DROP", "CREATE", "ALTER", "TRUNCATE", "MERGE", "UPSERT", "CALL",
    "EXEC", "EXECUTE", "INTO",
];

/// The sequence pseudo column that changes the sequence when a query reads it.
const SEQUENCE_ADVANCE: &str = "NEXTVAL";

/// Keywords not allowed anywhere in a DML statement.
const DANGEROUS_KEYWORDS: &[&str] = &["DROP", "TRUNCATE", "ALTER", "CREATE", "GRANT", "REVOKE"];

#[derive(Debug, PartialEq, Eq)]
enum Token {
    /// Unquoted word in upper case.
    Word(String),
    /// Content of a quoted identifier.
    Name(String),
    /// String literal.
    Literal,
    Open,
    Close,
    Semicolon,
    Comma,
    Other,
}

/// A tokenized SQL text.
#[derive(Debug)]
pub struct Script(Vec<Token>);

impl Script {
    /// Tokenize `sql`, rejecting unterminated literals and comments.
    pub fn parse(sql: &str) -> Result<Self, Error> {
        let mut chars = sql.chars().peekable();
        let mut tokens = Vec::new();
        while let Some(c) = chars.next() {
            let token = match c {
                '\'' => {
                    read_quoted(&mut chars, c)?;
                    Token::Literal
                }
                '"' => Token::Name(read_quoted(&mut chars, c)?),
                '-' if chars.next_if_eq(&'-').is_some() => {
                    skip_line_comment(&mut chars)?;
                    continue;
                }
                '/' if chars.next_if_eq(&'*').is_some() => {
                    skip_block_comment(&mut chars)?;
                    continue;
                }
                '(' => Token::Open,
                ')' => Token::Close,
                ';' => Token::Semicolon,
                ',' => Token::Comma,
                c if c.is_ascii_digit() => {
                    skip_number(c, &mut chars);
                    Token::Other
                }
                c if is_word(c) => Token::Word(read_word(c, &mut chars)),
                c if c.is_whitespace() => continue,
                _ => Token::Other,
            };
            tokens.push(token);
        }
        Ok(Self(tokens))
    }

    fn statements(&self) -> impl Iterator<Item = &[Token]> {
        self.0
            .split(|token| *token == Token::Semicolon)
            .filter(|statement| !statement.is_empty())
    }

    fn contains_any(&self, keywords: &[&str]) -> Option<&str> {
        self.0.iter().find_map(|token| match token {
            Token::Word(word) if keywords.contains(&word.as_str()) => Some(word.as_str()),
            _ => None,
        })
    }

    fn advances_sequence(&self) -> bool {
        self.0.iter().any(|token| match token {
            Token::Word(word) => word == SEQUENCE_ADVANCE,
            // ASSUMPTION: a quoted spelling in another case is refused too.
            Token::Name(name) => name.eq_ignore_ascii_case(SEQUENCE_ADVANCE),
            _ => false,
        })
    }

    fn takes_share_lock(&self) -> bool {
        self.0.windows(3).any(|window| {
            matches!(window, [Token::Word(a), Token::Word(b), Token::Word(c)]
                if a == "FOR" && b == "SHARE" && c == "LOCK")
        })
    }

    /// Require that every statement is a query that changes no database state: no write
    /// keyword, no sequence advance and no row lock.
    pub fn require_read_only(&self) -> Result<(), Error> {
        if self.statements().next().is_none() {
            return Err(Error::InvalidStatement("empty SQL statement".into()));
        }
        if !self.statements().all(is_read_only_statement)
            || self.contains_any(WRITE_KEYWORDS).is_some()
            || self.advances_sequence()
            || self.takes_share_lock()
        {
            return Err(Error::read_only_violation(
                "only queries that change no database state are accepted".into(),
            ));
        }
        Ok(())
    }

    /// The operation of the single DML statement that this script must consist of.
    pub fn dml_operation(&self) -> Result<DmlOperation, Error> {
        let mut statements = self.statements();
        let statement = statements
            .next()
            .ok_or_else(|| Error::InvalidStatement("empty SQL statement".into()))?;
        let operation = first_word(statement)
            .and_then(DmlOperation::from_keyword)
            .ok_or(Error::DmlNotAStatement)?;
        if statements.next().is_some() {
            return Err(Error::InvalidStatement(
                "multiple statements not allowed".into(),
            ));
        }
        if let Some(keyword) = self.contains_any(DANGEROUS_KEYWORDS) {
            return Err(Error::InvalidStatement(format!(
                "dangerous keyword detected: {keyword}"
            )));
        }
        Ok(operation)
    }

    /// Require a `WHERE` that belongs to the statement itself, not to a subquery.
    pub fn require_where_clause(&self, operation: DmlOperation) -> Result<(), Error> {
        let mut depth = 0_usize;
        for token in &self.0 {
            match token {
                Token::Open => depth += 1,
                Token::Close => depth = depth.saturating_sub(1),
                Token::Word(word) if depth == 0 && word == "WHERE" => return Ok(()),
                _ => {}
            }
        }
        Err(Error::DmlWhereClauseRequired(operation))
    }
}

fn first_word(statement: &[Token]) -> Option<&str> {
    match statement.first() {
        Some(Token::Word(word)) => Some(word),
        _ => None,
    }
}

fn is_read_only_statement(statement: &[Token]) -> bool {
    match statement {
        [Token::Word(word), rest @ ..] if word == "EXPLAIN" => {
            explained(rest).is_some_and(is_query)
        }
        _ => is_query(statement),
    }
}

/// The statement behind `PLAN [SET STATEMENT_NAME = '..'] FOR`.
fn explained(tokens: &[Token]) -> Option<&[Token]> {
    let [Token::Word(plan), rest @ ..] = tokens else {
        return None;
    };
    let rest = match rest {
        [
            Token::Word(set),
            Token::Word(name),
            Token::Other,
            Token::Literal,
            rest @ ..,
        ] if set == "SET" && name == "STATEMENT_NAME" => rest,
        _ => rest,
    };
    match rest {
        [Token::Word(keyword), query @ ..] if plan == "PLAN" && keyword == "FOR" => Some(query),
        _ => None,
    }
}

/// Whether the statement is a `SELECT`, possibly parenthesized or preceded by `WITH`.
fn is_query(mut tokens: &[Token]) -> bool {
    loop {
        match tokens {
            [Token::Open, rest @ ..] => tokens = rest,
            [Token::Word(word), rest @ ..] if word == "WITH" => tokens = after_ctes(rest),
            _ => return first_word(tokens) == Some("SELECT"),
        }
    }
}

/// The main statement after a `WITH` list, empty if there is none.
fn after_ctes(tokens: &[Token]) -> &[Token] {
    let mut depth = 0_usize;
    let mut rest = tokens;
    while let [token, tail @ ..] = rest {
        rest = tail;
        match token {
            Token::Open => depth += 1,
            Token::Close => {
                depth = depth.saturating_sub(1);
                let list_goes_on = match rest.first() {
                    Some(Token::Comma) => true,
                    Some(Token::Word(word)) => word == "AS",
                    _ => false,
                };
                if depth == 0 && !list_goes_on {
                    return rest;
                }
            }
            _ => {}
        }
    }
    rest
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '#')
}

fn read_word(first: char, chars: &mut Peekable<Chars<'_>>) -> String {
    let mut word = String::from(first);
    while let Some(c) = chars.next_if(|&c| is_word(c)) {
        word.push(c);
    }
    word.make_ascii_uppercase();
    word
}

/// Consume the rest of a numeric literal. A word written against it is a token of its own,
/// as no unquoted identifier starts with a digit.
fn skip_number(first: char, chars: &mut Peekable<Chars<'_>>) {
    if first == '0' && chars.next_if(|&c| matches!(c, 'x' | 'X')).is_some() {
        while chars.next_if(char::is_ascii_hexdigit).is_some() {}
        return;
    }
    skip_digits(chars);
    if chars.next_if_eq(&'.').is_some() {
        skip_digits(chars);
    }
    // `E` is an exponent only with digits behind it, else it starts a word.
    let mut exponent = chars.clone();
    if exponent.next_if(|&c| matches!(c, 'e' | 'E')).is_some() {
        exponent.next_if(|&c| matches!(c, '+' | '-'));
        if exponent.peek().is_some_and(char::is_ascii_digit) {
            skip_digits(&mut exponent);
            *chars = exponent;
        }
    }
}

fn skip_digits(chars: &mut Peekable<Chars<'_>>) {
    while chars.next_if(char::is_ascii_digit).is_some() {}
}

/// The text up to the closing quote; a doubled quote is an escaped one.
fn read_quoted(chars: &mut Peekable<Chars<'_>>, quote: char) -> Result<String, Error> {
    let mut text = String::new();
    while let Some(c) = chars.next() {
        if c == quote && chars.next_if_eq(&quote).is_none() {
            return Ok(text);
        }
        text.push(c);
    }
    Err(Error::InvalidStatement("unterminated quoted text".into()))
}

fn skip_line_comment(chars: &mut Peekable<Chars<'_>>) -> Result<(), Error> {
    // A lone CR is rejected: ending or not ending the comment there could differ from the server.
    if chars.find(|&c| matches!(c, '\r' | '\n')) == Some('\r') && chars.next_if_eq(&'\n').is_none()
    {
        return Err(Error::InvalidStatement(
            "carriage return inside a line comment".into(),
        ));
    }
    Ok(())
}

fn skip_block_comment(chars: &mut Peekable<Chars<'_>>) -> Result<(), Error> {
    while let Some(c) = chars.next() {
        if c == '*' && chars.next_if_eq(&'/').is_some() {
            return Ok(());
        }
        // Rejected because ending a nested comment or not could differ from the server.
        if c == '/' && chars.peek() == Some(&'*') {
            return Err(Error::InvalidStatement("nested block comment".into()));
        }
    }
    Err(Error::InvalidStatement("unterminated comment".into()))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

    fn read_only(sql: &str) -> Result<(), Error> {
        Script::parse(sql)?.require_read_only()
    }

    fn dml(sql: &str) -> Result<DmlOperation, Error> {
        let script = Script::parse(sql)?;
        let operation = script.dml_operation()?;
        if operation.requires_where_clause() {
            script.require_where_clause(operation)?;
        }
        Ok(operation)
    }

    #[test]
    fn read_only_allows_queries() {
        for sql in [
            "SELECT * FROM users",
            "  select id from t",
            "WITH a AS (SELECT 1), b AS (SELECT * FROM a) SELECT * FROM b",
            "EXPLAIN PLAN FOR SELECT * FROM t",
            "-- delete\nSELECT * FROM users /* drop table x */",
            "SELECT * FROM LOG WHERE MSG = 'user did delete file'",
            "SELECT 'please call me' FROM DUMMY",
            "SELECT * FROM T WHERE A = 'x;DROP me'",
            "SELECT A AS \"last update \" FROM T",
            "SELECT 'it''s; DELETE' FROM DUMMY",
            "SELECT update_count FROM t",
            "SELECT REPLACE(A, 'x', 'y') FROM T",
            "(SELECT 1 FROM DUMMY) UNION (SELECT 2 FROM DUMMY)",
            "SELECT S.CURRVAL FROM DUMMY",
            "SELECT 'S.NEXTVAL' FROM DUMMY",
            "SELECT NEXTVALUE, \"NEXTVAL_2\" FROM T",
            "SELECT * FROM T WHERE A = 'FOR SHARE LOCK' /* FOR SHARE LOCK */",
            "SELECT SHARE, LOCK FROM T",
            "((SELECT 1 FROM DUMMY));",
            "(WITH a AS (SELECT 1) SELECT * FROM a)",
            "WITH a (x) AS (SELECT 1) SELECT x FROM a",
            "WITH a AS (SELECT 1) (SELECT * FROM a)",
            "WITH a AS ((SELECT 1) UNION (SELECT 2)) SELECT * FROM a",
            "SELECT 2 - 1, 4 / 2 FROM DUMMY",
            "EXPLAIN PLAN SET STATEMENT_NAME = 'p' FOR SELECT * FROM t",
            "EXPLAIN PLAN FOR WITH a AS (SELECT 1) SELECT * FROM a",
            "SELECT 1\r\nFROM DUMMY -- note\r\nWHERE 1 = 1",
        ] {
            assert!(read_only(sql).is_ok(), "{sql}");
        }
    }

    #[test]
    fn read_only_rejects_writes() {
        for sql in [
            "INSERT INTO users VALUES (1)",
            "UPDATE users SET name = 'x'",
            "DELETE FROM users",
            "DROP TABLE users",
            "CREATE TABLE users (id INT)",
            "ALTER TABLE users ADD x INT",
            "TRUNCATE TABLE users",
            "MERGE INTO t USING s ON t.id = s.id",
            "UPSERT t VALUES (1, 'a')",
            "CALL my_procedure()",
            "EXEC my_procedure",
            "EXECUTE my_procedure",
            "/* c */ INSERT INTO users VALUES (1)",
            "-- c\nINSERT INTO users VALUES (1)",
            "WITH c AS (SELECT 1) DELETE FROM users",
            "SELECT 1; INSERT INTO t VALUES (1)",
            "SELECT 'a';DELETE FROM t",
        ] {
            assert_matches!(read_only(sql), Err(Error::ReadOnlyViolation(_)), "{sql}");
        }
    }

    #[test]
    fn read_only_rejects_queries_that_change_state() {
        for sql in [
            "SELECT S.NEXTVAL FROM DUMMY",
            "select s.nextval from dummy",
            "SELECT APP.S./* c */NextVal FROM DUMMY",
            "SELECT \"S\".\"NEXTVAL\" FROM DUMMY",
            "SELECT S.\"nextval\" FROM DUMMY",
            "WITH a AS (SELECT S.NEXTVAL AS ID FROM DUMMY) SELECT * FROM a",
            "EXPLAIN PLAN FOR SELECT S.NEXTVAL FROM DUMMY",
            "SELECT * FROM T FOR SHARE LOCK",
            "SELECT * FROM T WHERE A = 1FOR SHARE LOCK",
            "SELECT * FROM T for share lock NOWAIT",
            "SELECT * FROM T FOR /* c */ SHARE\n-- c\nLOCK",
            "SELECT * FROM (SELECT * FROM T FOR SHARE LOCK)",
        ] {
            assert_matches!(read_only(sql), Err(Error::ReadOnlyViolation(_)), "{sql}");
        }
    }

    #[test]
    fn a_word_written_against_a_number_is_read_on_its_own() {
        for number in [
            "1", "1.5", "1.", ".5", "1E5", "1.e5", "1e+5", "1E-5", "0x1F",
        ] {
            let sql = format!("SELECT {number}INTO T2 FROM T");
            assert_matches!(read_only(&sql), Err(Error::ReadOnlyViolation(_)), "{sql}");
        }
        for sql in [
            "SELECT 1E5, 1e-5, 0x1F, 1.5 FROM DUMMY",
            "SELECT T1INTO, A_1FOR, X2E FROM T",
        ] {
            assert_matches!(read_only(sql), Ok(()), "{sql}");
        }
        assert_matches!(
            dml("DELETE FROM T WHERE A = 1DROP"),
            Err(Error::InvalidStatement(_))
        );
    }

    #[test]
    fn read_only_rejects_sql_without_a_statement() {
        for sql in ["", "  \n ", ";", "-- note", "/* note */"] {
            let result = Script::parse(sql).unwrap().require_read_only();
            assert_matches!(result, Err(Error::InvalidStatement(_)), "{sql:?}");
        }
    }

    #[test]
    fn read_only_accepts_only_query_statements() {
        for sql in [
            "GRANT SELECT ON SCHEMA S TO U",
            "REVOKE SELECT ON SCHEMA S FROM U",
            "RENAME TABLE A TO B",
            "REPLACE T VALUES (1) WITH PRIMARY KEY",
            "EXPORT S.\"*\" AS CSV INTO '/dir'",
            "IMPORT FROM CSV FILE '/f.csv' INTO T",
            "COMMENT ON TABLE T IS 'x'",
            "LOCK TABLE T IN EXCLUSIVE MODE",
            "SET SCHEMA S",
            "COMMIT",
            "DO BEGIN SELECT 1 FROM DUMMY; END",
            "DO BEGIN\rREPLACE T VALUES (1);\rEND",
            "SELECT 1 FROM DUMMY; COMMIT",
            "(REPLACE T VALUES (1))",
            "()",
            "(",
            "WITH a AS (SELECT 1) REPLACE T SELECT * FROM a",
            "WITH a AS (SELECT 1) (REPLACE T VALUES (1))",
            "WITH a AS (SELECT 1)",
            "EXPLAIN",
            "EXPLAIN SELECT 1 FROM DUMMY",
            "EXPLAIN PLAN FOR REPLACE T VALUES (1)",
            "EXPLAIN PLAN FOR GRANT SELECT ON SCHEMA S TO U",
            "EXPLAIN PLAN SET STATEMENT_NAME = 'p' FOR DO BEGIN END",
            "EXPLAIN PLAN FOR SQL PLAN CACHE ENTRY 1",
            "EXPLAIN OTHER FOR SELECT 1 FROM DUMMY",
            "EXPLAIN PLAN OTHER SELECT 1 FROM DUMMY",
            "EXPLAIN PLAN SET OTHER = 'p' FOR SELECT 1 FROM DUMMY",
            "EXPLAIN PLAN OTHER STATEMENT_NAME = 'p' FOR SELECT 1 FROM DUMMY",
            "WITH a AS (SELECT f(1) SELECT) REPLACE T VALUES (1)",
            "SELECT 1 - 1 FROM DUMMY; COMMIT",
            "SELECT * INTO T2 FROM T",
            "(SELECT * INTO T2 FROM T)",
            "WITH a AS (SELECT 1) SELECT * INTO T2 FROM a",
            "SELECT 4 / 2 FROM DUMMY; COMMIT",
        ] {
            assert_matches!(read_only(sql), Err(Error::ReadOnlyViolation(_)), "{sql}");
        }
    }

    #[test]
    fn a_lone_carriage_return_does_not_end_a_line_comment() {
        assert_matches!(
            read_only("-- note\rSELECT 1 FROM DUMMY"),
            Err(Error::InvalidStatement(_))
        );
    }

    #[test]
    fn a_block_comment_must_not_contain_an_opening_marker() {
        for sql in [
            "/* /* */ SELECT 1 FROM DUMMY",
            "/* /* */ SELECT 1 FROM DUMMY */ REPLACE T VALUES (1)",
            "SELECT 1 /*/* */",
        ] {
            assert_matches!(read_only(sql), Err(Error::InvalidStatement(_)), "{sql}");
        }
        assert!(read_only("/*/ a * b / c **/ SELECT 1 FROM DUMMY").is_ok());
    }

    #[test]
    fn dml_accepts_single_statements() {
        for sql in [
            "INSERT INTO users VALUES (1);",
            "DELETE FROM T\nWHERE ID = 1",
            "delete from users where id = 1",
            "INSERT INTO T VALUES ('please create ticket')",
            "INSERT INTO T VALUES ('a;b')",
            "UPDATE T SET A = 1 WHERE B IN (SELECT B FROM U)",
            "UPDATE T SET A = (1 + 2) WHERE B = 1",
        ] {
            assert!(dml(sql).is_ok(), "{sql}");
        }
    }

    #[test]
    fn dml_requires_a_statement_level_where() {
        for sql in [
            "UPDATE T SET A = 'x where y'",
            "UPDATE T SET A = (SELECT B FROM U WHERE C = 1)",
            "DELETE FROM users",
            "DELETE FROM \"WHERE\"",
        ] {
            assert_matches!(dml(sql), Err(Error::DmlWhereClauseRequired(_)), "{sql}");
        }
    }

    #[test]
    fn dml_rejects_other_input() {
        assert_matches!(dml("SELECT * FROM t"), Err(Error::DmlNotAStatement));
        assert_matches!(dml("DROP TABLE t"), Err(Error::DmlNotAStatement));
        for sql in [
            "",
            "INSERT INTO t VALUES (1); DELETE FROM t",
            "INSERT INTO t SELECT * FROM (DROP TABLE x)",
            "INSERT INTO t VALUES ('open",
            "DELETE FROM t /* open",
        ] {
            assert_matches!(dml(sql), Err(Error::InvalidStatement(_)), "{sql}");
        }
    }
}

#[cfg(test)]
mod properties {
    use proptest::prelude::*;

    use super::*;

    fn read_only(sql: &str) -> bool {
        Script::parse(sql).is_ok_and(|script| script.require_read_only().is_ok())
    }

    proptest! {
        #[test]
        fn arbitrary_text_never_panics(sql in any::<String>()) {
            if let Ok(script) = Script::parse(&sql) {
                let _verdicts = (script.require_read_only(), script.dml_operation());
            }
        }

        #[test]
        fn quoted_text_and_comments_never_change_the_verdict(text in any::<String>()) {
            // The one identifier whose content matters.
            prop_assume!(!text.eq_ignore_ascii_case(SEQUENCE_ADVANCE));
            let literal = text.replace('\'', "''");
            let identifier = text.replace('"', "\"\"");
            let block = text.replace("*/", "* /").replace("/*", "/ *");
            let line = text.replace(['\r', '\n'], " ");
            let literal = format!("SELECT '{literal}' FROM DUMMY");
            let identifier = format!("SELECT 1 AS \"{identifier}\" FROM DUMMY");
            let block = format!("SELECT 1 /* {block} */ FROM DUMMY");
            let line = format!("SELECT 1 FROM DUMMY -- {line}");
            for sql in [literal, identifier, block, line] {
                prop_assert!(read_only(&sql), "{sql}");
            }
        }

        #[test]
        fn a_write_keyword_behind_a_number_is_always_rejected(
            keyword in prop::sample::select(WRITE_KEYWORDS),
            number in "([0-9]{1,4}(\\.[0-9]{0,3})?|\\.[0-9]{1,3})([eE][+-]?[0-9]{1,3})?",
        ) {
            let sql = format!("SELECT {number}{keyword} FROM DUMMY");
            prop_assert!(!read_only(&sql), "{sql}");
        }

        #[test]
        fn a_bare_write_keyword_is_always_rejected(
            keyword in prop::sample::select(WRITE_KEYWORDS),
            before in "[ \t\n();]{0,8}",
            after in "[ \t\n();]{0,8}",
        ) {
            let sql = format!("SELECT 1 {before} {} {after}", keyword.to_lowercase());
            prop_assert!(!read_only(&sql), "{sql}");
        }

        #[test]
        fn a_statement_not_starting_as_a_query_is_always_rejected(
            word in "[a-zA-Z_]{1,12}",
            before in "([ \t\r\n]|/\\* c \\*/|-- c\n){0,4}",
            tail in ".{0,40}",
        ) {
            prop_assume!(!["SELECT", "WITH", "EXPLAIN"].contains(&word.to_ascii_uppercase().as_str()));
            let sql = format!("{before}{word} {tail}");
            prop_assert!(!read_only(&sql), "{sql}");
        }

        #[test]
        fn accepted_dml_is_one_statement_starting_with_its_operation(sql in "[a-zA-Z'\"();*/\\- \n]{0,40}") {
            let Ok(script) = Script::parse(&sql) else { return Ok(()) };
            if let Ok(operation) = script.dml_operation() {
                prop_assert_eq!(script.statements().count(), 1);
                let first = script.statements().next().and_then(first_word);
                prop_assert_eq!(first, Some(operation.as_str()));
            }
        }
    }
}
