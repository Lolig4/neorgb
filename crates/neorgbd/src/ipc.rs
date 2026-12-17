//! JSON lines over a Unix socket: `{"id":1,"method":"state","params":{}}`.

use crate::{Shared, api};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Error, ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    dir.unwrap_or_else(std::env::temp_dir).join("neorgb.sock")
}

/// Take the socket.  Fails if another service answers there: two of them must
/// never drive the same devices.
pub fn listen(path: &Path) -> std::io::Result<UnixListener> {
    if UnixStream::connect(path).is_ok() {
        return Err(Error::new(ErrorKind::AddrInUse, "neorgbd is already running (systemctl --user stop neorgbd)"));
    }
    let _ = std::fs::remove_file(path);
    let l = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(l)
}

pub fn serve(shared: Arc<Shared>, listener: UnixListener) {
    for stream in listener.incoming().flatten() {
        let shared = shared.clone();
        std::thread::spawn(move || {
            let _ = client(&shared, stream); // ends when the app goes away
        });
    }
}

fn client(shared: &Shared, stream: UnixStream) -> std::io::Result<()> {
    let mut out = stream.try_clone()?;
    for line in BufReader::new(stream).lines() {
        let reply = match serde_json::from_str::<Value>(&line?) {
            Ok(req) => match api::call(shared, req["method"].as_str().unwrap_or(""), &req["params"]) {
                Ok(r) => json!({"id": req["id"], "result": r}),
                Err(e) => json!({"id": req["id"], "error": e}),
            },
            Err(e) => json!({"id": null, "error": e.to_string()}),
        };
        out.write_all(format!("{reply}\n").as_bytes())?;
    }
    Ok(())
}
