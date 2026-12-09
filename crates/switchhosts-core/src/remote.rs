use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use url::Url;

const MAX_REMOTE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    #[error("remote URL is empty")]
    EmptyUrl,
    #[error("unsupported remote URL: {0}")]
    UnsupportedUrl(String),
    #[error("network request failed: {0}")]
    Network(String),
    #[error("remote server returned HTTP {0}")]
    HttpStatus(u16),
    #[error("remote content is larger than 16 MiB")]
    TooLarge,
    #[error("remote content is not valid UTF-8: {0}")]
    InvalidUtf8(String),
    #[error("cannot read {path}: {message}")]
    File { path: PathBuf, message: String },
}

pub fn fetch_remote_hosts(input: &str) -> Result<String, RemoteError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(RemoteError::EmptyUrl);
    }

    let direct_path = PathBuf::from(input);
    if direct_path.is_file() {
        return read_file(&direct_path);
    }

    let normalized = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let url =
        Url::parse(&normalized).map_err(|error| RemoteError::UnsupportedUrl(error.to_string()))?;
    match url.scheme() {
        "file" => {
            let path = url
                .to_file_path()
                .map_err(|_| RemoteError::UnsupportedUrl(url.to_string()))?;
            read_file(&path)
        }
        "http" | "https" => fetch_http(url),
        scheme => Err(RemoteError::UnsupportedUrl(scheme.to_string())),
    }
}

fn read_file(path: &PathBuf) -> Result<String, RemoteError> {
    let metadata = std::fs::metadata(path).map_err(|error| RemoteError::File {
        path: path.clone(),
        message: error.to_string(),
    })?;
    if metadata.len() > MAX_REMOTE_BYTES {
        return Err(RemoteError::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|error| RemoteError::File {
        path: path.clone(),
        message: error.to_string(),
    })?;
    decode_utf8(bytes)
}

fn fetch_http(url: Url) -> Result<String, RemoteError> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(45))
        .user_agent(concat!("RsHosts/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| RemoteError::Network(error.to_string()))?;
    let mut response = client
        .get(url)
        .send()
        .map_err(|error| RemoteError::Network(error.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(RemoteError::HttpStatus(status.as_u16()));
    }
    let mut bytes = Vec::new();
    response
        .by_ref()
        .take(MAX_REMOTE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| RemoteError::Network(error.to_string()))?;
    if bytes.len() as u64 > MAX_REMOTE_BYTES {
        return Err(RemoteError::TooLarge);
    }
    decode_utf8(bytes)
}

fn decode_utf8(bytes: Vec<u8>) -> Result<String, RemoteError> {
    let content =
        String::from_utf8(bytes).map_err(|error| RemoteError::InvalidUtf8(error.to_string()))?;
    Ok(content.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn fetches_a_local_file_url_and_normalizes_newlines() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("remote hosts.txt");
        std::fs::write(&path, "10.0.0.1 remote.test\r\n").unwrap();
        let url = Url::from_file_path(&path).unwrap();
        let content = fetch_remote_hosts(url.as_str()).unwrap();
        assert_eq!(content, "10.0.0.1 remote.test\n");
    }

    #[test]
    fn fetches_an_http_subscription() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request);
            let body = b"10.0.0.2 http.test\n";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        });

        let content = fetch_remote_hosts(&format!("http://{address}/hosts")).unwrap();
        server.join().unwrap();
        assert_eq!(content, "10.0.0.2 http.test\n");
    }
}
