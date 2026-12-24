//! 单实例：已有实例在运行时，新启动的进程把要打开的文件交给它、让它的窗口到前台，然后退出。
//!
//! 已有实例在本机回环地址上监听一个随机端口，端口与随机口令写在数据目录的 `notelet.port`。
//! 数据目录只有当前用户能读，其它用户的进程连得上端口也拿不到口令。
//! 监听线程阻塞在 `accept` 上，空闲时不占 CPU。
//!
//! 协议：客户端发一行 JSON（[`Message`]），服务端校验口令后回 `ok\n`。

use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::fileio::{atomic_write, read_optional};
use crate::store::DataDir;

/// 已有实例收到的请求。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Request {
    /// 要打开的文件，已是绝对路径；为空时只把窗口带到前台。
    pub open: Vec<PathBuf>,
}

/// 写在 `notelet.port` 里的连接信息。
#[derive(Debug, Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Message {
    token: String,
    #[serde(default)]
    open: Vec<PathBuf>,
}

/// 连接、读写的超时。对方卡住时不让启动等太久。
const TIMEOUT: Duration = Duration::from_secs(2);

/// 一条请求的最大字节数，防止对方发来没有换行的超长数据。
const MAX_MESSAGE: u64 = 64 * 1024;

const ENDPOINT_FILE: &str = "notelet.port";

/// 开始接收其它进程的请求，每收到一个就在监听线程里调用 `on_request`。
/// 要在拿到实例锁之后调用，否则会覆盖正在运行的实例的连接信息。
pub fn serve(data: &DataDir, on_request: impl Fn(Request) + Send + 'static) -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let token = random_token()?;
    let endpoint = Endpoint {
        port,
        token: token.clone(),
    };
    atomic_write(
        &data.root().join(ENDPOINT_FILE),
        serde_json::to_string(&endpoint)?.as_bytes(),
    )?;

    std::thread::Builder::new()
        .name("notelet-instance".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                match read_request(stream, &token) {
                    Ok(Some(request)) => on_request(request),
                    Ok(None) => log::warn!("rejected an instance request with a wrong token"),
                    Err(error) => log::warn!("failed to read an instance request: {error}"),
                }
            }
        })?;
    Ok(())
}

/// 读一条请求并回复。口令不对时返回 `Ok(None)`，不回复。
fn read_request(stream: TcpStream, token: &str) -> io::Result<Option<Request>> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut line = String::new();
    BufReader::new((&stream).take(MAX_MESSAGE)).read_line(&mut line)?;
    let message: Message = serde_json::from_str(&line)?;
    if message.token != token {
        return Ok(None);
    }

    (&stream).write_all(b"ok\n")?;
    Ok(Some(Request { open: message.open }))
}

/// 把请求交给正在运行的实例。连接信息不存在、对方没响应或口令不对时返回错误。
pub fn send(data: &DataDir, request: &Request) -> io::Result<()> {
    let bytes = read_optional(&data.root().join(ENDPOINT_FILE))?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no instance endpoint"))?;
    let endpoint: Endpoint = serde_json::from_slice(&bytes)?;

    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
    let stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let message = Message {
        token: endpoint.token,
        open: request.open.clone(),
    };
    let mut line = serde_json::to_string(&message)?;
    line.push('\n');
    (&stream).write_all(line.as_bytes())?;

    let mut reply = String::new();
    BufReader::new((&stream).take(16)).read_line(&mut reply)?;
    if reply.trim() != "ok" {
        return Err(io::Error::new(
            io::ErrorKind::ConnectionRefused,
            "the running instance did not accept the request",
        ));
    }
    Ok(())
}

fn random_token() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// 把系统发来的 `file://` 地址换成路径，如 macOS 上从 Finder 打开文件时收到的地址。
/// 不是本机文件地址时返回 `None`。
pub fn path_from_file_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(rest)
        .decode_utf8()
        .ok()?;
    Some(PathBuf::from(decoded.as_ref()))
}
#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn requests_reach_the_running_instance() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = DataDir::new(dir.path());
        let (tx, rx) = mpsc::channel();
        serve(&data, move |request| tx.send(request).expect("send")).expect("serve");

        let request = Request {
            open: vec![PathBuf::from("/tmp/a.txt")],
        };
        send(&data, &request).expect("send request");
        assert_eq!(rx.recv_timeout(TIMEOUT).expect("received"), request);

        send(&data, &Request::default()).expect("send empty request");
        assert_eq!(
            rx.recv_timeout(TIMEOUT).expect("received"),
            Request::default()
        );
    }

    #[test]
    fn wrong_token_is_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = DataDir::new(dir.path());
        let (tx, rx) = mpsc::channel();
        serve(&data, move |request| tx.send(request).expect("send")).expect("serve");

        let path = data.root().join(ENDPOINT_FILE);
        let mut endpoint: Endpoint =
            serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("parse");
        endpoint.token = "wrong".into();
        std::fs::write(&path, serde_json::to_string(&endpoint).expect("json")).expect("write");

        assert!(send(&data, &Request::default()).is_err());
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn sending_without_a_running_instance_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(send(&DataDir::new(dir.path()), &Request::default()).is_err());
    }

    #[test]
    fn file_urls_become_paths() {
        assert_eq!(
            path_from_file_url("file:///Users/a/My%20Notes/%E7%AC%94%E8%AE%B0.md"),
            Some(PathBuf::from("/Users/a/My Notes/笔记.md"))
        );
        assert_eq!(
            path_from_file_url("file://localhost/tmp/a.txt"),
            Some(PathBuf::from("/tmp/a.txt"))
        );
        assert_eq!(path_from_file_url("https://example.com/a.txt"), None);
        assert_eq!(path_from_file_url("file://server/share/a.txt"), None);
    }
}
