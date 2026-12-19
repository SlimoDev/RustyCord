//! Hand-controlled HTTP for actor integration tests. No external endpoint.
use serde_json::Value;
use std::{net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::{mpsc, oneshot},
    task::JoinHandle,
};

pub(super) struct LoopbackHttp {
    address: SocketAddr,
    requests: mpsc::Receiver<Request>,
    worker: JoinHandle<()>,
}

pub(super) struct Request {
    pub(super) path: String,
    pub(super) post: Option<Value>,
    response: oneshot::Sender<(u16, Value, Option<u64>)>,
}

impl Request {
    pub(super) fn reply(self, status: u16, body: Value) {
        let _ = self.response.send((status, body, None));
    }

    pub(super) fn reply_after(self, status: u16, body: Value, seconds: u64) {
        let _ = self.response.send((status, body, Some(seconds)));
    }
}

impl LoopbackHttp {
    pub(super) async fn start() -> Self {
        Self::listen(false).await
    }
    pub(super) async fn with_message_posts() -> Self {
        Self::listen(true).await
    }
    async fn listen(allow_messages: bool) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, requests) = mpsc::channel(8);
        let worker = tokio::spawn(async move {
            loop {
                let (socket, peer) = listener.accept().await.unwrap();
                assert!(peer.ip().is_loopback());
                let mut reader = BufReader::new(socket);
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap() == 0 { continue; }
                let mut words = line.split_whitespace();
                let post = words.next() == Some("POST");
                let path = words.next().unwrap().to_owned();
                assert!(path.starts_with("/api/v9/"));
                assert!(line.starts_with("GET ") || (post && allow_messages && path.ends_with("/messages")));
                let mut length = 0;
                // Discard headers, including the fixture credential.
                loop {
                    line.clear();
                    if reader.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" { break; }
                    if let Some((name, value)) = line.split_once(':') && name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
                let post = if post {
                    assert!((1..=16384).contains(&length));
                    let mut bytes = vec![0; length];
                    reader.read_exact(&mut bytes).await.unwrap();
                    Some(serde_json::from_slice(&bytes).unwrap())
                } else { None };
                let (response, reply) = oneshot::channel();
                if sender.send(Request { path, post, response }).await.is_err() { return; }
                let Ok((status, data, wait)) = reply.await else { continue; };
                let extra = wait.map(|n| format!("Retry-After: {n}\r\n")).unwrap_or_default();
                let body = data.to_string();
                let header = format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n", body.len());
                let mut stream = reader.into_inner();
                // Navigation may retire a read while the fixture is answering it.
                if stream.write_all(header.as_bytes()).await.is_ok() {
                    let _ = stream.write_all(body.as_bytes()).await;
                }
            }
        });
        Self { address, requests, worker }
    }

    pub(super) fn addr(&self) -> SocketAddr { self.address }

    pub(super) async fn next(&mut self) -> Request {
        tokio::time::timeout(Duration::from_secs(5), self.requests.recv())
            .await.expect("actor did not issue its expected read").expect("HTTP fixture stopped")
    }

    pub(super) fn try_next(&mut self) -> Option<Request> { self.requests.try_recv().ok() }
}

impl Drop for LoopbackHttp {
    fn drop(&mut self) { self.worker.abort(); }
}
