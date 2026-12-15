//! The client against a one-shot in-process HTTP server: checks method, path encoding,
//! auth header, request body and error mapping without a daemon.
use cooling_client::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

type Reply = (&'static str, &'static str, &'static str);

/// Serves the given replies in order, one connection each; the handle yields the raw requests.
fn serve_seq(replies: Vec<Reply>) -> (String, thread::JoinHandle<Vec<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let h = thread::spawn(move || {
        let mut reqs = Vec::new();
        for (status, extra, body) in replies {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(i) = text.find("\r\n\r\n") {
                    let cl = text[..i]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if buf.len() >= i + 4 + cl {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",
                body.len()
            );
            s.write_all(head.as_bytes()).unwrap();
            s.write_all(body.as_bytes()).unwrap();
            reqs.push(String::from_utf8_lossy(&buf).to_string());
        }
        reqs
    });
    (url, h)
}

fn serve(
    status: &'static str,
    extra: &'static str,
    body: &'static str,
) -> (String, thread::JoinHandle<String>) {
    let (url, h) = serve_seq(vec![(status, extra, body)]);
    (url, thread::spawn(move || h.join().unwrap().remove(0)))
}

#[test]
fn manual_duty_request_shape() {
    let (url, h) = serve("200 OK", "", "");
    Client::new(&url)
        .with_token("cc_abc")
        .set_manual_duty("uid1", "GPU fan/1", 55)
        .unwrap();
    let req = h.join().unwrap();
    assert!(
        req.starts_with("PUT /devices/uid1/settings/GPU%20fan%2F1/manual HTTP/1.1"),
        "{req}"
    );
    assert!(
        req.to_lowercase().contains("authorization: bearer cc_abc"),
        "{req}"
    );
    assert!(req.ends_with(r#"{"speed_fixed":55}"#), "{req}");
}

#[test]
fn reset_is_put_without_body() {
    let (url, h) = serve("200 OK", "", "");
    Client::new(&url)
        .with_token("t")
        .reset_channel("u", "fan1")
        .unwrap();
    let req = h.join().unwrap();
    assert!(
        req.starts_with("PUT /devices/u/settings/fan1/reset HTTP/1.1"),
        "{req}"
    );
}

#[test]
fn assign_profile_body() {
    let (url, h) = serve("200 OK", "", "");
    Client::new(&url)
        .with_token("t")
        .set_channel_profile("u", "fan1", "p1")
        .unwrap();
    assert!(h.join().unwrap().ends_with(r#"{"profile_uid":"p1"}"#));
}

#[test]
fn delete_profile_and_status_error_mapping() {
    let (url, h) = serve("403 Forbidden", "", r#"{"error":"read-only token"}"#);
    let e = Client::new(&url)
        .with_token("ro")
        .delete_profile("p 1")
        .unwrap_err();
    let req = h.join().unwrap();
    assert!(req.starts_with("DELETE /profiles/p%201 HTTP/1.1"), "{req}");
    assert!(e.is_auth());
    assert!(matches!(e, Error::Status { status: 403, ref body } if body.contains("read-only")));
}

#[test]
fn login_keeps_session_cookie_and_sends_basic_auth() {
    let (url, h) = serve_seq(vec![
        (
            "200 OK",
            "Set-Cookie: cc=SESSIONVALUE; HttpOnly; Path=/\r\n",
            "",
        ),
        ("200 OK", "", include_str!("fixtures/health.json")),
    ]);
    let c = Client::new(&url).login("coolAdmin").unwrap();
    assert_eq!(c.health().unwrap().details.version, "5.2.0");
    let reqs = h.join().unwrap();
    assert!(reqs[0].starts_with("POST /login HTTP/1.1"), "{}", reqs[0]);
    assert!(
        reqs[0].contains("Basic Q0NBZG1pbjpjb29sQWRtaW4="),
        "{}",
        reqs[0]
    );
    assert!(reqs[1].starts_with("GET /health HTTP/1.1"), "{}", reqs[1]);
    assert!(
        reqs[1].contains("cookie: cc=SESSIONVALUE") || reqs[1].contains("Cookie: cc=SESSIONVALUE"),
        "{}",
        reqs[1]
    );
}

#[test]
fn unreachable_daemon_is_a_transport_error() {
    let e = Client::new("http://127.0.0.1:1").handshake().unwrap_err();
    assert!(matches!(e, Error::Transport(_)), "{e}");
}

#[test]
fn handshake_needs_no_credentials() {
    let (url, h) = serve("200 OK", "", include_str!("fixtures/handshake.json"));
    assert!(Client::new(&url).handshake().unwrap().shake);
    assert!(!h.join().unwrap().to_lowercase().contains("authorization"));
}
