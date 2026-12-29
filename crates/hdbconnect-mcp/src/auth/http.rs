//! The HTTP client of the authentication code, used for OIDC discovery and JWKS downloads.

use std::pin::Pin;
use std::time::Duration;

use openidconnect::{AsyncHttpClient, HttpRequest, HttpResponse};
use url::{Host, Url};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY_BYTES: usize = 1024 * 1024;

/// Why an exchange with an identity provider failed.
#[derive(Debug, thiserror::Error)]
pub(super) enum HttpFault {
    #[error("the URL must use https; plain http is accepted for loopback hosts only")]
    Insecure,
    #[error("HTTP status {0}")]
    Status(reqwest::StatusCode),
    #[error("the response body exceeds {} bytes", MAX_BODY_BYTES)]
    TooLarge,
    #[error(transparent)]
    Transport(#[from] reqwest::Error),
    #[error(transparent)]
    Response(#[from] openidconnect::http::Error),
}

/// A client that follows no redirects, requires `https` except towards loopback, and reads at
/// most [`MAX_BODY_BYTES`] of a response.
#[derive(Debug, Clone)]
pub(super) struct AuthHttpClient {
    tls: reqwest::Client,
    /// Plain http is safe only while it stays on this host, so it must not go through a proxy.
    loopback: reqwest::Client,
}

impl AuthHttpClient {
    pub(super) fn new() -> reqwest::Result<Self> {
        let builder = || {
            reqwest::Client::builder()
                .timeout(REQUEST_TIMEOUT)
                // Following redirects would expose discovery to SSRF.
                .redirect(reqwest::redirect::Policy::none())
        };
        Ok(Self {
            tls: builder().build()?,
            loopback: builder().no_proxy().build()?,
        })
    }

    /// The body of a successful `GET url`.
    pub(super) async fn get(&self, url: Url) -> Result<Vec<u8>, HttpFault> {
        let response = self
            .send(reqwest::Request::new(reqwest::Method::GET, url))
            .await?;
        if !response.status().is_success() {
            return Err(HttpFault::Status(response.status()));
        }
        Ok(response.into_body())
    }

    async fn send(&self, request: reqwest::Request) -> Result<HttpResponse, HttpFault> {
        let client = match request.url().scheme() {
            "https" => &self.tls,
            "http" if is_loopback(request.url()) => &self.loopback,
            _ => return Err(HttpFault::Insecure),
        };
        let mut response = client.execute(request).await?;

        let mut builder = openidconnect::http::Response::builder()
            .status(response.status())
            .version(response.version());
        for (name, value) in response.headers() {
            builder = builder.header(name, value);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if chunk.len() > MAX_BODY_BYTES - body.len() {
                return Err(HttpFault::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(builder.body(body)?)
    }
}

/// `openidconnect` brings its own client only with `ring`.
impl<'c> AsyncHttpClient<'c> for AuthHttpClient {
    type Error = HttpFault;
    type Future = Pin<Box<dyn Future<Output = Result<HttpResponse, HttpFault>> + Send + 'c>>;

    fn call(&'c self, request: HttpRequest) -> Self::Future {
        Box::pin(async move { self.send(request.try_into()?).await })
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        Some(Host::Domain(name)) => name == "localhost",
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// Answers one request with `response` and returns the URL to send it to.
    async fn serve_once(response: Vec<u8>) -> Url {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _read = socket.read(&mut [0; 1024]).await.unwrap();
            // The client may hang up before an oversized body is written out.
            socket.write_all(&response).await.ok();
        });
        Url::parse(&format!("http://{address}/")).unwrap()
    }

    fn ok_response(body: &[u8]) -> Vec<u8> {
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        [head.as_bytes(), body].concat()
    }

    #[tokio::test]
    async fn redirects_are_returned_unfollowed() {
        let url = serve_once(
            b"HTTP/1.1 302 Found\r\nlocation: /x\r\ncontent-length: 2\r\n\r\nhi".to_vec(),
        )
        .await;
        let request = openidconnect::http::Request::get(url.as_str())
            .body(Vec::new())
            .unwrap();

        let response = AuthHttpClient::new().unwrap().call(request).await.unwrap();

        assert_eq!(response.status(), 302);
        assert_eq!(response.headers()["location"], "/x");
        assert_eq!(response.body(), b"hi");
    }

    #[tokio::test]
    async fn a_status_other_than_success_is_reported() {
        let url =
            serve_once(b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\n\r\n".to_vec())
                .await;

        let result = AuthHttpClient::new().unwrap().get(url).await;

        assert_matches!(result, Err(HttpFault::Status(status)) if status == 503);
    }

    #[tokio::test]
    async fn a_body_over_the_limit_is_refused() {
        let client = AuthHttpClient::new().unwrap();

        let url = serve_once(ok_response(&vec![b'a'; MAX_BODY_BYTES])).await;
        assert_eq!(client.get(url).await.unwrap().len(), MAX_BODY_BYTES);

        let url = serve_once(ok_response(&vec![b'a'; MAX_BODY_BYTES + 1])).await;
        assert_matches!(client.get(url).await, Err(HttpFault::TooLarge));
    }

    #[tokio::test]
    async fn plain_http_is_refused_except_towards_loopback() {
        let client = AuthHttpClient::new().unwrap();
        for url in [
            "http://idp.example.com/jwks",
            "http://192.0.2.1/jwks",
            "ftp://127.0.0.1/jwks",
        ] {
            let result = client.get(Url::parse(url).unwrap()).await;
            assert_matches!(result, Err(HttpFault::Insecure), "{url}");
        }
        for url in ["http://localhost/", "http://127.1.2.3/", "http://[::1]/"] {
            assert!(is_loopback(&Url::parse(url).unwrap()), "{url}");
        }
    }
}
