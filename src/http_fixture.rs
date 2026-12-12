use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;

use serde_json::Value;

/// A one-request-per-connection HTTP server answering by request line.
pub(crate) fn serve(
    count: usize,
    mut answer: impl FnMut(&str, &str) -> (u16, Value) + Send + 'static,
) -> String {
    serve_with_headers(count, move |line, body, _| answer(line, body))
}

pub(crate) fn serve_with_headers(
    count: usize,
    mut answer: impl FnMut(&str, &str, &str) -> (u16, Value) + Send + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming().take(count) {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            let mut length = 0;
            let mut headers = String::new();
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                headers.push_str(&header);
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let (status, reply) =
                answer(&request_line, &String::from_utf8(body).unwrap(), &headers);
            let reply = if status == 204 || (status == 201 && reply.is_null()) {
                String::new()
            } else {
                reply.to_string()
            };
            write!(
                stream,
                "HTTP/1.1 {status} X\r\ncontent-type: application/fhir+json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
    format!("http://{address}")
}

pub(crate) fn request_url(line: &str) -> reqwest::Url {
    let target = line.split_whitespace().nth(1).unwrap();
    reqwest::Url::parse(&format!("http://localhost{target}")).unwrap()
}
