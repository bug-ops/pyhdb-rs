//! Edge-biased input strategies for the differential tests.
//!
//! Random inputs alone almost never reach the places where the kernels change behaviour:
//! the 2^127 and 10^38 borders, a scale difference of 38 or 76, the `i64` nanosecond limits.
//! Every strategy therefore mixes a fixed set of edge values with random values, and the
//! offline tests of this module check that each edge set is reachable.

use bigdecimal::num_bigint::{BigInt, Sign};
use proptest::prelude::*;
use proptest::sample::select;

use crate::upstream_render::{
    DAYDATE_RAW_MAX, LONGDATE_RAW_MAX, SECONDDATE_RAW_MAX, SECONDTIME_RAW_MAX, render_daydate,
    render_longdate, render_seconddate, render_secondtime,
};
use crate::wire::{
    Column, ConvertInput, DecimalInput, FitFixedInput, FixedWidth, Request, RescaleInput,
    RescaleKernel, RoundInput, Rounding, TemporalInput, TemporalKind, TextInput,
};

/// Bit positions at which a binary power sits next to a type border.
const BINARY_EDGES: [u32; 10] = [63, 64, 112, 113, 126, 127, 128, 254, 255, 256];
/// Exponents at which a decimal power sits next to a precision border.
const DECIMAL_EDGES: [u32; 8] = [18, 19, 37, 38, 39, 75, 76, 77];
/// Raw `LONGDATE` values around the `i64` nanosecond window, 106 751 days either side of 1970.
const LONGDATE_WINDOW: (i64, i64) = (
    (719_162 - 106_752) * 864_000_000_000,
    (719_162 + 106_752) * 864_000_000_000,
);

/// Characters spliced into valid temporal text by the mutation strategy.
const MUTANTS: [char; 12] = [
    'x',
    ' ',
    '+',
    '-',
    ':',
    'T',
    '.',
    '0',
    '9',
    '\u{e9}',
    '\u{663}',
    '\u{1f600}',
];

/// Calendar labels `YYYY-02-29` for the 12 years that only the Julian calendar knows.
#[must_use]
pub fn julian_only_labels() -> Vec<String> {
    (1_u32..=15)
        .map(|century| century * 100)
        .filter(|year| year % 400 != 0)
        .map(|year| format!("{year:04}-02-29"))
        .collect()
}

/// Fixed mantissas at the borders of `i64`, `i128`, `i256` and the decimal precisions.
#[must_use]
pub fn edge_mantissas() -> Vec<BigInt> {
    let one = BigInt::from(1_u8);
    let positive: Vec<BigInt> = BINARY_EDGES
        .iter()
        .flat_map(|&bits| {
            let power = BigInt::from(2_u8).pow(bits);
            [&power - &one, power.clone(), power + &one]
        })
        .chain(DECIMAL_EDGES.iter().flat_map(|&exponent| {
            let power = BigInt::from(10_u8).pow(exponent);
            [&power - &one, power.clone(), power + &one]
        }))
        .chain([BigInt::from(2_u8).pow(113), BigInt::from(1_u8)])
        .collect();
    let negative = positive.iter().map(|value| -value).collect::<Vec<_>>();
    std::iter::once(BigInt::from(0_u8))
        .chain(positive)
        .chain(negative)
        .collect()
}

/// A mantissa: an edge value, a small value or a random value of up to 296 bits.
pub fn mantissa() -> BoxedStrategy<BigInt> {
    let random = (any::<bool>(), prop::collection::vec(any::<u8>(), 0..=37)).prop_map(
        |(negative, bytes)| {
            let sign = if negative { Sign::Minus } else { Sign::Plus };
            BigInt::from_bytes_be(sign, &bytes)
        },
    );
    prop_oneof![
        3 => select(edge_mantissas()),
        2 => (-1_000_i64..1_000).prop_map(BigInt::from),
        3 => random,
    ]
    .boxed()
}

/// A mantissa that fits `i128`, for the kernel that takes one.
pub fn i128_mantissa() -> BoxedStrategy<i128> {
    let edges: Vec<i128> = edge_mantissas()
        .iter()
        .filter_map(|value| i128::try_from(value).ok())
        .collect();
    prop_oneof![
        3 => select(edges),
        2 => -1_000_i128..1_000,
        3 => any::<i128>(),
    ]
    .boxed()
}

/// Scale differences worth trying for `mantissa`: the type borders, the bit length of the
/// mantissa and its neighbours, and the `i64` extremes.
#[must_use]
pub fn scale_diff_edges(mantissa: &BigInt) -> Vec<i64> {
    let bits = i64::try_from(mantissa.bits()).unwrap_or(i64::MAX);
    let mut edges = vec![i64::MIN, i64::MIN + 1, i64::MAX, 0];
    for magnitude in [1, 38, 39, 76, 77, bits, bits.saturating_add(1)] {
        edges.push(magnitude);
        edges.push(magnitude.saturating_neg());
    }
    edges
}

/// A scale difference for `mantissa`: an edge, a HANA exponent or a small random value.
pub fn scale_diff_for(mantissa: &BigInt) -> BoxedStrategy<i64> {
    prop_oneof![
        5 => select(scale_diff_edges(mantissa)),
        2 => -6_143_i64..=6_144,
        2 => -200_i64..=200,
    ]
    .boxed()
}

/// Requests for the three exact rescale kernels.
pub fn rescale_request() -> BoxedStrategy<Request> {
    let wide = mantissa()
        .prop_flat_map(|mantissa| {
            let diff = scale_diff_for(&mantissa);
            (
                Just(mantissa),
                diff,
                prop_oneof![Just(RescaleKernel::ToI128), Just(RescaleKernel::ToI256)],
            )
        })
        .prop_map(|(mantissa, diff, kernel)| rescale(kernel, mantissa, diff));
    let narrow = i128_mantissa()
        .prop_flat_map(|mantissa| {
            let big = BigInt::from(mantissa);
            (Just(mantissa), scale_diff_for(&big))
        })
        .prop_map(|(mantissa, diff)| rescale(RescaleKernel::I128, BigInt::from(mantissa), diff));
    prop_oneof![wide, narrow].boxed()
}

fn rescale(kernel: RescaleKernel, mantissa: BigInt, diff: i64) -> Request {
    Request::Rescale(RescaleInput {
        kernel,
        mantissa: mantissa.into(),
        scale_diff: diff.into(),
    })
}

/// Requests for `round_half_even`: dropped digits at 0 to 40, around the bit length, and
/// `u64::MAX`.
pub fn round_request() -> BoxedStrategy<Request> {
    mantissa()
        .prop_flat_map(|mantissa| {
            let bits = mantissa.bits();
            let dropped = prop_oneof![
                4 => 0_u64..=40,
                2 => select(vec![
                    bits.saturating_sub(1),
                    bits,
                    bits.saturating_add(1),
                    u64::MAX,
                ]),
                1 => 0_u64..=200,
            ];
            (Just(mantissa), dropped)
        })
        .prop_map(|(mantissa, dropped)| {
            Request::RoundHalfEven(RoundInput {
                mantissa: mantissa.into(),
                dropped: dropped.into(),
            })
        })
        .boxed()
}

/// A column: `Decimal128` with precision 1 to 38 and scale 0 to precision, edges included,
/// or the floating-point `Decimal256`.
pub fn column() -> BoxedStrategy<Column> {
    let fixed = (1_u8..=38).prop_flat_map(|precision| {
        let scale = prop_oneof![
            Just(0_u8),
            Just(precision),
            Just(1_u8.min(precision)),
            0..=precision,
        ];
        scale.prop_map(move |scale| Column::Decimal128 { precision, scale })
    });
    prop_oneof![
        4 => fixed,
        1 => Just(Column::Decimal256),
        1 => Just(Column::Decimal128 { precision: 38, scale: 38 }),
        1 => Just(Column::Decimal128 { precision: 1, scale: 0 }),
    ]
    .boxed()
}

/// The target scale of `column`.
#[must_use]
pub const fn target_scale(column: Column) -> i64 {
    match column {
        Column::Decimal128 { scale, .. } => scale as i64,
        Column::Decimal256 => 38,
    }
}

/// Requests for a whole decimal conversion; the source scale is chosen so that the scale
/// difference to the column hits the rescale edges.
pub fn convert_request() -> BoxedStrategy<Request> {
    (
        column(),
        prop_oneof![Just(Rounding::Exact), Just(Rounding::HalfEven)],
        mantissa(),
    )
        .prop_flat_map(|(column, rounding, mantissa)| {
            let diff = scale_diff_for(&mantissa);
            let exponent = diff.prop_map(move |diff| target_scale(column).saturating_sub(diff));
            (Just(column), Just(rounding), Just(mantissa), exponent)
        })
        .prop_map(|(column, rounding, mantissa, exponent)| {
            Request::Convert(ConvertInput {
                column,
                rounding,
                mantissa: mantissa.into(),
                exponent: exponent.into(),
            })
        })
        .boxed()
}

/// Exponents of the leading digit around the borders of the floating `DECIMAL` wire format.
const LEADING_EDGES: [i64; 12] = [
    -6144, -6143, -6142, 0, 1, 6143, 6144, 6145, 6146, 6178, 6179, 6180,
];
/// Exponents of decimal text around the `i64` borders, where the shortened exponent clamps.
const EXPONENT_EDGES: [i64; 8] = [
    i64::MAX,
    i64::MAX - 1,
    i64::MAX - 40,
    i64::MIN,
    i64::MIN + 1,
    i64::MIN + 40,
    2_147_483_647,
    -2_147_483_648,
];

/// Number of decimal digits of `mantissa`, at least 1.
fn digit_count(mantissa: &BigInt) -> i64 {
    i64::try_from(mantissa.magnitude().to_string().len()).unwrap_or(i64::MAX)
}

/// A decimal number whose leading digit sits at an edge of the wire exponent range, or
/// whose scale is small or arbitrary.
pub fn decimal_input() -> BoxedStrategy<DecimalInput> {
    let at_edge = (mantissa(), select(LEADING_EDGES.to_vec())).prop_map(|(mantissa, leading)| {
        let scale = digit_count(&mantissa) - 1 - leading;
        DecimalInput {
            mantissa: mantissa.into(),
            scale: scale.into(),
        }
    });
    let near = (mantissa(), -80_i64..=80).prop_map(|(mantissa, scale)| DecimalInput {
        mantissa: mantissa.into(),
        scale: scale.into(),
    });
    let wide = (mantissa(), -20_000_i64..=20_000).prop_map(|(mantissa, scale)| DecimalInput {
        mantissa: mantissa.into(),
        scale: scale.into(),
    });
    prop_oneof![4 => at_edge, 3 => near, 1 => wide].boxed()
}

/// A decimal text of one of the shapes the grammar knows, short or long.
fn long_decimal_text() -> BoxedStrategy<String> {
    (
        any::<bool>(),
        0_usize..=30,
        30_usize..=110,
        0_u8..=4,
        prop::collection::vec(1_u8..=9, 110),
        prop::collection::vec(0_u8..=9, 110),
        prop_oneof![
            3 => Just(None),
            3 => (-7_000_i64..=7_000).prop_map(Some),
            2 => select(EXPONENT_EDGES.to_vec()).prop_map(Some),
        ],
        0_usize..=140,
        any::<bool>(),
    )
        .prop_map(
            |(negative, zeros, total, last, nonzero, any_digit, exponent, point, underscore)| {
                let last = match last {
                    0 => total,
                    1 => 39,
                    2 => 40,
                    3 => 41,
                    _ => total - 1,
                }
                .clamp(1, total);
                let mut digits = String::new();
                for index in 0..total {
                    let digit = if index == 0 || index + 1 == last {
                        nonzero[index]
                    } else if index < last {
                        any_digit[index]
                    } else {
                        0
                    };
                    digits.push(char::from(b'0' + digit));
                }
                let mut text = String::from(if negative { "-" } else { "" });
                text.push_str(&"0".repeat(zeros));
                if point <= digits.len() {
                    text.push_str(&digits[..point]);
                    text.push('.');
                    text.push_str(&digits[point..]);
                } else {
                    text.push_str(&digits);
                }
                if underscore {
                    text.insert(text.len() / 2, '_');
                }
                if let Some(exponent) = exponent {
                    text.push('e');
                    text.push_str(&exponent.to_string());
                }
                text
            },
        )
        .boxed()
}

/// Fixed decimal texts at the grammar borders of `BigDecimal` parsing and of shortening.
#[must_use]
pub fn decimal_text_edges() -> Vec<String> {
    let at_limit = "7".repeat(64);
    let over_limit = format!("{at_limit}7");
    [
        "",
        "0",
        "-0",
        "+0",
        ".",
        "-",
        "e5",
        "1e",
        "1e+",
        "1.",
        ".5",
        "1.2.3",
        "+-1",
        "1__0",
        "_1",
        "1_",
        "1e1_0",
        "1E5",
        "1e-0",
        "0e6144",
        "0e-6143",
        "00.00",
        "inf",
        "NaN",
        "1e99999999999999999999999999999999999999",
        "1e999999999999999999999999999999999999999",
        "1e-99999999999999999999999999999999999999",
    ]
    .map(str::to_owned)
    .into_iter()
    .chain([at_limit, over_limit])
    .chain([
        format!("1{}", "0".repeat(70)),
        format!("0.{}1", "0".repeat(70)),
        format!("1{}1", "0".repeat(39)),
        format!("1{}1", "0".repeat(38)),
        format!("1{}1", "0".repeat(40)),
        format!("{}1e5", "0".repeat(70)),
        format!("{}e5", "0".repeat(70)),
        format!("1.{}", "0".repeat(70)),
        format!("1{}e-5", "0".repeat(70)),
        format!("_{}", "1".repeat(70)),
        format!("{}_", "1".repeat(70)),
        format!("{}__{}", "1".repeat(35), "1".repeat(35)),
        format!("{}.{}.{}", "1".repeat(30), "2".repeat(20), "3".repeat(20)),
        format!("{}..{}", "1".repeat(35), "2".repeat(35)),
        format!(".{}", "1".repeat(70)),
        format!("{}e1.5", "1".repeat(70)),
        format!("{}e+5", "1".repeat(70)),
        format!("+{}", "1".repeat(70)),
        format!("-+{}", "1".repeat(70)),
        format!(".+{}", "5".repeat(70)),
        format!(".-{}", "5".repeat(70)),
        format!(".+{}", "0".repeat(70)),
        format!(".-{}", "0".repeat(70)),
        "+.+".to_owned(),
        ".++".to_owned(),
        ".+_".to_owned(),
        ".+5".to_owned(),
        ".-5".to_owned(),
    ])
    .chain(EXPONENT_EDGES.iter().flat_map(|exponent| {
        let digits = "123456789".repeat(5);
        [
            format!("{digits}e{exponent}"),
            format!("-{digits}.5e{exponent}"),
            format!("0.{}{digits}e{exponent}", "0".repeat(30)),
            format!("{}1e{exponent}", "0".repeat(70)),
        ]
    }))
    .collect()
}

/// Texts with signs around the point, a separator next to a sign, short and long bodies.
fn signed_decimal_text() -> BoxedStrategy<String> {
    let sign = select(vec!["", "+", "-", "++", "+-"]);
    let body = select(vec![
        "5".repeat(70),
        "0".repeat(70),
        format!("{}5", "0".repeat(69)),
        "5".to_owned(),
        "0".to_owned(),
        "12.5".to_owned(),
        String::new(),
    ]);
    (
        sign.clone(),
        sign,
        select(vec!["", "_"]),
        body.clone(),
        body,
        0_u8..4,
    )
        .prop_map(
            |(first, second, separator, left, right, shape)| match shape {
                0 => format!("{first}{separator}.{second}{left}"),
                1 => format!("{first}{left}.{second}{right}"),
                2 => format!("{first}{second}{separator}{left}"),
                _ => format!("{first}.{second}{separator}{left}"),
            },
        )
        .boxed()
}

/// Decimal text: edges, texts of 30 to 110 digits, renders of edge numbers and arbitrary text.
pub fn decimal_text() -> BoxedStrategy<String> {
    let rendered = (mantissa(), select(LEADING_EDGES.to_vec())).prop_map(|(mantissa, leading)| {
        format!("{mantissa}e{}", leading - (digit_count(&mantissa) - 1))
    });
    prop_oneof![
        3 => select(decimal_text_edges()),
        4 => long_decimal_text(),
        3 => signed_decimal_text(),
        3 => rendered,
        1 => "[-+0-9._eE]{0,24}",
        1 => "\\PC{0,80}",
    ]
    .boxed()
}

/// Requests for `parse_decimal`.
pub fn parse_decimal_request() -> BoxedStrategy<Request> {
    decimal_text()
        .prop_map(|text| Request::ParseDecimal(TextInput { text }))
        .boxed()
}

/// Requests for `shortened`.
pub fn shortened_request() -> BoxedStrategy<Request> {
    decimal_text()
        .prop_map(|text| Request::Shortened(TextInput { text }))
        .boxed()
}

/// Requests for `fit_floating`.
pub fn fit_floating_request() -> BoxedStrategy<Request> {
    decimal_input().prop_map(Request::FitFloating).boxed()
}

/// Requests for `driver_encode`.
pub fn driver_encode_request() -> BoxedStrategy<Request> {
    decimal_input().prop_map(Request::DriverEncode).boxed()
}

/// Requests for `fit_fixed`: a layout and a number whose digit count sits at the 39-digit
/// border and at the border of the layout.
pub fn fit_fixed_request() -> BoxedStrategy<Request> {
    let scale = prop_oneof![
        4 => -2_i16..=40,
        2 => select(vec![i16::MIN, -40, -39, 38, 39, 40, i16::MAX]),
    ];
    let width = prop_oneof![
        Just(FixedWidth::Fixed8),
        Just(FixedWidth::Fixed12),
        Just(FixedWidth::Fixed16)
    ];
    (width, scale, mantissa(), -45_i64..=45)
        .prop_map(|(width, param_scale, mantissa, shift)| {
            Request::FitFixed(FitFixedInput {
                number: DecimalInput {
                    mantissa: mantissa.into(),
                    scale: (i64::from(param_scale) + shift).into(),
                },
                width,
                param_scale,
            })
        })
        .boxed()
}

/// Fixed texts at the borders of each temporal grammar.
#[must_use]
pub fn temporal_edges(kind: TemporalKind) -> Vec<String> {
    let julian = julian_only_labels();
    match kind {
        TemporalKind::Date => julian
            .into_iter()
            .chain(
                [
                    "0001-01-01",
                    "0001-01-02",
                    "0001-01-03",
                    "1582-10-04",
                    "1582-10-05",
                    "1582-10-14",
                    "1582-10-15",
                    "1500-03-01",
                    "9999-12-31",
                    "1970-01-01",
                    "0000-01-01",
                    "10000-01-01",
                    "2026-02-30",
                    "2024-02-29",
                    "2000-02-29",
                    "1600-02-29",
                    "0400-02-29",
                    "2100-02-29",
                    "2024-00-10",
                    "2024-13-10",
                    "2024-01-00",
                ]
                .map(str::to_owned),
            )
            .collect(),
        TemporalKind::Time => [
            "00:00:00", "23:59:59", "24:00:00", "25:00:00", "00:60:00", "00:00:60", "99:99:99",
        ]
        .map(str::to_owned)
        .to_vec(),
        TemporalKind::Datetime => julian
            .into_iter()
            .map(|label| format!("{label}T00:00:00"))
            .chain(
                [
                    "1677-09-21T00:12:43.1452241",
                    "1677-09-21T00:12:43.1452242",
                    "2262-04-11T23:47:16.8547758",
                    "2262-04-11T23:47:16.8547759",
                    "0001-01-01T00:00:00",
                    "9999-12-31T23:59:59.9999999",
                    "1970-01-01T00:00:00",
                    "1970-01-01T24:00:00",
                    "2000-02-29T00:00:00",
                    "1600-02-29T00:00:00",
                    "0400-02-29T00:00:00",
                    "2000-02-29T12:34:56.1234567",
                    "1970-01-01T00:00:00.abcdefg",
                    "1970-01-01T00:00:00.000000",
                    "1970-01-01T00:00:00.00000000",
                    "1970-01-01 00:00:00",
                    "2026-02-30T24:00:00",
                    "0000-01-01T00:00:00",
                    "0001-01-02T00:00:00",
                    "0001-01-03T00:00:00",
                    "1500-02-20T12:00:00",
                    "1582-10-04T23:59:59.9999999",
                    "1582-10-10T00:00:00",
                    "1582-10-15T00:00:00",
                    "1969-12-31T23:59:59.9999999",
                ]
                .map(str::to_owned),
            )
            .collect(),
    }
}

/// Valid and near-valid texts of `kind`: renders of random raw values, and the edge texts.
fn temporal_bases(kind: TemporalKind) -> BoxedStrategy<String> {
    let edges = select(temporal_edges(kind));
    match kind {
        TemporalKind::Date => prop_oneof![
            3 => (0..=DAYDATE_RAW_MAX).prop_map(render_daydate),
            1 => (0..=600_000_i32).prop_map(render_daydate),
            2 => edges,
        ]
        .boxed(),
        TemporalKind::Time => prop_oneof![
            3 => (0..=SECONDTIME_RAW_MAX).prop_map(render_secondtime),
            1 => edges,
        ]
        .boxed(),
        TemporalKind::Datetime => prop_oneof![
            2 => (0..=SECONDDATE_RAW_MAX).prop_map(render_seconddate),
            2 => (0..=LONGDATE_RAW_MAX).prop_map(render_longdate),
            3 => (LONGDATE_WINDOW.0..=LONGDATE_WINDOW.1).prop_map(render_longdate),
            2 => edges,
        ]
        .boxed(),
    }
}

/// One single-position corruption of `text`: replace a character, truncate or extend.
fn mutations(text: &str) -> BoxedStrategy<String> {
    let chars: Vec<char> = text.chars().collect();
    let length = chars.len();
    let replace = {
        let chars = chars.clone();
        (0..length.max(1), select(MUTANTS.to_vec())).prop_map(move |(position, mutant)| {
            let mut copy = chars.clone();
            if let Some(slot) = copy.get_mut(position) {
                *slot = mutant;
            }
            copy.into_iter().collect::<String>()
        })
    };
    let truncate = {
        let chars = chars.clone();
        (0..=length).prop_map(move |keep| chars.iter().take(keep).collect::<String>())
    };
    let extend = select(MUTANTS.to_vec()).prop_map(move |mutant| {
        let mut copy = chars.clone();
        copy.push(mutant);
        copy.into_iter().collect::<String>()
    });
    prop_oneof![3 => replace, 1 => truncate, 1 => extend].boxed()
}

/// Requests for the three temporal parsers: valid renders, edges, their single-position
/// mutations, and arbitrary short text.
pub fn temporal_request() -> BoxedStrategy<Request> {
    prop_oneof![
        Just(TemporalKind::Date),
        Just(TemporalKind::Time),
        Just(TemporalKind::Datetime)
    ]
    .prop_flat_map(|kind| (Just(kind), temporal_text(kind)))
    .prop_map(|(kind, text)| Request::ParseTemporal(TemporalInput { kind, text }))
    .boxed()
}

/// Valid renders, edges, their single-position mutations and arbitrary short text of `kind`.
fn temporal_text(kind: TemporalKind) -> BoxedStrategy<String> {
    prop_oneof![
        4 => temporal_bases(kind),
        4 => temporal_bases(kind).prop_flat_map(|text| mutations(&text)),
        1 => "\\PC{0,30}",
    ]
    .boxed()
}

/// Requests for the microsecond timestamp of the datetime texts.
pub fn timestamp_micros_request() -> BoxedStrategy<Request> {
    temporal_text(TemporalKind::Datetime)
        .prop_map(|text| Request::TimestampMicros(TextInput { text }))
        .boxed()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::test_runner::TestRunner;

    use super::*;
    use crate::rust_side::evaluate;
    use crate::wire::{InexactKind, InvalidKind, Number, Outcome};

    fn samples<T: std::fmt::Debug>(strategy: &BoxedStrategy<T>, count: usize) -> Vec<T> {
        let mut runner = TestRunner::deterministic();
        (0..count)
            .filter_map(|_| strategy.new_tree(&mut runner).ok())
            .map(|tree| tree.current())
            .collect()
    }

    fn outcome_classes(strategy: &BoxedStrategy<Request>, count: usize) -> BTreeSet<String> {
        samples(strategy, count)
            .iter()
            .filter_map(|request| evaluate(request).ok())
            .map(|outcome| match outcome {
                Outcome::Value(Number::Integer(_)) => "value".to_owned(),
                Outcome::Value(Number::Decimal(_)) => "decimal".to_owned(),
                Outcome::Inexact(InexactKind::ScaleLoss) => "scale_loss".to_owned(),
                Outcome::Inexact(InexactKind::Overflow) => "overflow".to_owned(),
                Outcome::Invalid(kind) => format!("invalid_{kind:?}"),
                Outcome::Text(_) => "text".to_owned(),
                Outcome::Shortened(_) => "shortened".to_owned(),
                Outcome::Fit(fit) => format!("fit_{fit:?}"),
                Outcome::BindError(kind) => format!("bind_{kind:?}"),
                Outcome::Wire(_) => "wire".to_owned(),
            })
            .collect()
    }

    #[test]
    fn test_edge_mantissas_cover_the_type_borders() {
        let edges = edge_mantissas();
        let power = |base: u8, exponent: u32| BigInt::from(base).pow(exponent);
        for expected in [
            BigInt::from(0),
            power(2, 127),
            power(2, 127) - 1,
            -power(2, 127),
            power(2, 255) + 1,
            power(2, 113),
            power(10, 38) + 1,
            power(10, 76) - 1,
            -power(10, 77),
        ] {
            assert!(edges.contains(&expected), "{expected}");
        }
    }

    #[test]
    fn test_scale_diff_edges_follow_the_bit_length() {
        let edges = scale_diff_edges(&BigInt::from(2_u8).pow(127));
        for expected in [
            i64::MIN,
            i64::MAX,
            0,
            38,
            -39,
            76,
            -77,
            128,
            -128,
            129,
            -129,
        ] {
            assert!(edges.contains(&expected), "{expected}");
        }
    }

    #[test]
    fn test_julian_labels_are_the_twelve_centurial_non_leap_years() {
        let labels = julian_only_labels();
        assert_eq!(labels.len(), 12);
        assert_eq!(labels.first().map(String::as_str), Some("0100-02-29"));
        assert_eq!(labels.last().map(String::as_str), Some("1500-02-29"));
    }

    #[test]
    fn test_rescale_strategy_reaches_every_outcome() {
        let classes = outcome_classes(&rescale_request(), 3_000);
        for expected in ["value", "scale_loss", "overflow"] {
            assert!(classes.contains(expected), "{classes:?}");
        }
    }

    #[test]
    fn test_convert_strategy_reaches_every_outcome() {
        let classes = outcome_classes(&convert_request(), 3_000);
        for expected in ["value", "scale_loss", "overflow"] {
            assert!(classes.contains(expected), "{classes:?}");
        }
    }

    #[test]
    fn test_temporal_strategy_reaches_every_outcome() {
        let classes = outcome_classes(&temporal_request(), 6_000);
        for kind in [
            InvalidKind::Malformed,
            InvalidKind::Date,
            InvalidKind::Time,
            InvalidKind::Range,
        ] {
            assert!(
                classes.contains(&format!("invalid_{kind:?}")),
                "{classes:?}"
            );
        }
        assert!(classes.contains("value"), "{classes:?}");
    }

    #[test]
    fn test_timestamp_micros_strategy_reaches_every_outcome() {
        let classes = outcome_classes(&timestamp_micros_request(), 6_000);
        for expected in ["value", "invalid_Malformed", "invalid_Date", "invalid_Time"] {
            assert!(classes.contains(expected), "{classes:?}");
        }
    }

    #[test]
    fn test_decimal_text_reaches_long_text_with_late_nonzero_digits() {
        let late = |text: &String| {
            let mantissa = text.split(['e', 'E']).next().unwrap_or_default();
            let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
            digits
                .trim_start_matches('0')
                .chars()
                .skip(40)
                .any(|digit| digit != '0')
        };
        let texts = samples(&decimal_text(), 3_000);
        assert!(texts.iter().any(|text| text.len() > 64 && late(text)));
        assert!(texts.iter().any(|text| text.len() <= 64));
    }

    #[test]
    fn test_parse_decimal_strategy_reaches_numbers_and_rejections() {
        let classes = outcome_classes(&parse_decimal_request(), 3_000);
        assert!(classes.contains("decimal"), "{classes:?}");
        assert!(classes.contains("bind_NotANumber"), "{classes:?}");
    }

    #[test]
    fn test_shortened_strategy_reaches_text_and_rejection() {
        let classes = outcome_classes(&shortened_request(), 3_000);
        assert!(classes.contains("text"), "{classes:?}");
        assert!(classes.contains("bind_NotANumber"), "{classes:?}");
    }

    #[test]
    fn test_fit_strategies_reach_every_outcome() {
        let floating = outcome_classes(&fit_floating_request(), 6_000);
        for expected in ["fit_AsIs", "shortened", "bind_OutOfRange", "bind_Corrupted"] {
            assert!(floating.contains(expected), "{floating:?}");
        }
        let fixed = outcome_classes(&fit_fixed_request(), 6_000);
        for expected in ["fit_AsIs", "fit_Zero", "bind_OutOfRange"] {
            assert!(fixed.contains(expected), "{fixed:?}");
        }
    }

    #[test]
    fn test_driver_encode_strategy_reaches_wire_and_refusal() {
        let classes = outcome_classes(&driver_encode_request(), 3_000);
        assert!(classes.contains("wire"), "{classes:?}");
        assert!(classes.contains("invalid_ExponentRange"), "{classes:?}");
    }

    #[test]
    fn test_every_request_satisfies_the_preconditions() {
        for strategy in [
            rescale_request(),
            round_request(),
            convert_request(),
            temporal_request(),
            timestamp_micros_request(),
            parse_decimal_request(),
            driver_encode_request(),
            shortened_request(),
            fit_floating_request(),
            fit_fixed_request(),
        ] {
            for request in samples(&strategy, 1_000) {
                assert!(evaluate(&request).is_ok(), "{request:?}");
            }
        }
    }
}
