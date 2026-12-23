use std::time::Duration;

use anyhow::{Context as _, Result};
use futures::{AsyncReadExt as _, FutureExt as _, future::BoxFuture};
use gpui_kit::http_client::{
    AsyncBody, HttpClient, Inner, RedirectPolicy, RequestTimeout, Response, Url, http,
};
use reqwest::{header::HeaderValue, redirect};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// GPUI's HTTP transport, used for resources such as remote markdown images.
///
/// Requests run on the application's Tokio runtime and responses are buffered
/// there, so GPUI executors never poll Tokio-bound I/O. Followed redirects use
/// reqwest's default hop limit, including for `RedirectPolicy::FollowLimit`.
pub struct CastleHttpClient {
    following_redirects: reqwest::Client,
    without_redirects: reqwest::Client,
    user_agent: HeaderValue,
    runtime: tokio::runtime::Handle,
}

impl CastleHttpClient {
    pub fn new(user_agent: &str, runtime: tokio::runtime::Handle) -> Result<Self> {
        let user_agent = HeaderValue::from_str(user_agent).context("invalid HTTP user agent")?;
        let client = |policy| {
            reqwest::Client::builder()
                .user_agent(user_agent.clone())
                .connect_timeout(CONNECT_TIMEOUT)
                .pool_idle_timeout(POOL_IDLE_TIMEOUT)
                .redirect(policy)
                .build()
                .context("failed to build HTTP client")
        };
        Ok(Self {
            following_redirects: client(redirect::Policy::default())?,
            without_redirects: client(redirect::Policy::none())?,
            user_agent,
            runtime,
        })
    }

    fn client_for(&self, policy: Option<&RedirectPolicy>) -> &reqwest::Client {
        match policy {
            Some(RedirectPolicy::NoFollow) => &self.without_redirects,
            Some(RedirectPolicy::FollowLimit(_) | RedirectPolicy::FollowAll) | None => {
                &self.following_redirects
            }
        }
    }
}

impl HttpClient for CastleHttpClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        Some(&self.user_agent)
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        request: http::Request<AsyncBody>,
    ) -> BoxFuture<'static, Result<Response<AsyncBody>>> {
        let (parts, body) = request.into_parts();
        let mut builder = self
            .client_for(parts.extensions.get::<RedirectPolicy>())
            .request(parts.method, parts.uri.to_string())
            .headers(parts.headers);
        if let Some(RequestTimeout(timeout)) = parts.extensions.get::<RequestTimeout>() {
            builder = builder.timeout(*timeout);
        }

        let task = self.runtime.spawn(async move {
            let mut response = builder.body(read_body(body).await?).send().await?;
            let mut converted = http::Response::builder()
                .status(response.status())
                .version(response.version())
                .body(AsyncBody::empty())?;
            *converted.headers_mut() = std::mem::take(response.headers_mut());
            *converted.body_mut() = AsyncBody::from_bytes(response.bytes().await?);
            anyhow::Ok(converted)
        });
        let abort_on_drop = AbortOnDrop(task.abort_handle());
        async move {
            let _abort_on_drop = abort_on_drop;
            task.await.context("HTTP request task stopped")?
        }
        .boxed()
    }
}

async fn read_body(body: AsyncBody) -> Result<reqwest::Body> {
    Ok(match body.0 {
        Inner::Empty => reqwest::Body::default(),
        Inner::Bytes(cursor) => cursor.into_inner().into(),
        Inner::AsyncReader(mut reader) => {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes).await?;
            bytes.into()
        }
    })
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    use super::*;

    fn serve_once(response: &'static str) -> (String, JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("test server should bind");
        let address = listener
            .local_addr()
            .expect("test server should have an address");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("client should connect");
            let mut request_lines = Vec::new();
            let mut reader = BufReader::new(stream.try_clone().expect("stream should clone"));
            loop {
                let mut line = String::new();
                reader
                    .read_line(&mut line)
                    .expect("request should be readable");
                if line.trim_end().is_empty() {
                    break;
                }
                request_lines.push(line.trim_end().to_owned());
            }
            stream
                .write_all(response.as_bytes())
                .expect("response should be writable");
            request_lines
        });
        (format!("http://{address}/image.png"), server)
    }

    async fn read_response_body(response: Response<AsyncBody>) -> Vec<u8> {
        let mut bytes = Vec::new();
        response
            .into_body()
            .read_to_end(&mut bytes)
            .await
            .expect("response body should be readable");
        bytes
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sends_user_agent_and_returns_buffered_response() {
        let (url, server) = serve_once(
            "HTTP/1.1 200 OK\r\ncontent-type: image/png\r\ncontent-length: 5\r\nconnection: close\r\n\r\nimage",
        );
        let client = CastleHttpClient::new("castle-test", tokio::runtime::Handle::current())
            .expect("client should build");

        let response = client
            .get(&url, AsyncBody::empty(), true)
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), http::StatusCode::OK);
        assert_eq!(response.headers()["content-type"], "image/png");
        assert_eq!(read_response_body(response).await, b"image");
        let request_lines = server.join().expect("server should finish");
        assert!(
            request_lines
                .iter()
                .any(|line| line.eq_ignore_ascii_case("user-agent: castle-test")),
            "request should carry the Castle user agent: {request_lines:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_follow_policy_returns_the_redirect_response() {
        let (url, server) = serve_once(
            "HTTP/1.1 302 Found\r\nlocation: /moved.png\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        );
        let client = CastleHttpClient::new("castle-test", tokio::runtime::Handle::current())
            .expect("client should build");

        let response = client
            .get(&url, AsyncBody::empty(), false)
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), http::StatusCode::FOUND);
        assert_eq!(response.headers()["location"], "/moved.png");
        server.join().expect("server should finish");
    }
}
