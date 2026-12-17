//! Acies GUI: una scacchiera minimale per giocare contro un motore UCI.
//!
//! Il programma è un piccolo server HTTP locale (solo libreria standard) che:
//! - serve una pagina (`index.html`, incorporata nell'eseguibile) con la scacchiera;
//! - avvia il motore scelto dalla cartella `motori/` e gli parla in UCI;
//! - apre la pagina in una finestra di Edge in modalità "app" (senza barre del browser).
//!
//! Quando nessuno lo usa, tutto resta bloccato in attesa (accept / lettura): consumo ~0.
//! La pagina tiene aperta una connessione (`/api/alive`): quando la finestra si chiude la
//! connessione cade e il programma esce, chiudendo anche il motore.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PORT: u16 = 47123;
const PAGE: &str = include_str!("index.html");

/// Il motore in uso (None se non ce n'è nessuno o non è partito).
static CURRENT: Mutex<Option<Arc<Engine>>> = Mutex::new(None);
/// Ultimo errore di avvio del motore, da mostrare nella pagina.
static ENGINE_ERROR: Mutex<String> = Mutex::new(String::new());
/// Pagine aperte (connessioni `/api/alive`).
static OPEN_PAGES: AtomicUsize = AtomicUsize::new(0);

fn main() {
    let listener = match TcpListener::bind(("127.0.0.1", PORT)) {
        Ok(listener) => listener,
        // Porta occupata: quasi certamente il programma è già aperto. Basta aprire la finestra.
        Err(_) => {
            open_window();
            return;
        }
    };
    if let Some(newest) = list_engines().first() {
        switch_engine(newest);
    }
    open_window();
    // Se la finestra non si apre mai, non restiamo in giro.
    exit_if_unused(Duration::from_secs(60));
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || handle(stream));
    }
}

// ---------------------------------------------------------------------------
// Motore UCI
// ---------------------------------------------------------------------------

struct Engine {
    file: String,
    name: String,
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    /// Righe stampate dal motore. Chi la tiene bloccata sta facendo una ricerca.
    lines: Mutex<Receiver<String>>,
}

impl Engine {
    fn start(path: &Path) -> Result<Engine, String> {
        let mut command = Command::new(path);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(dir) = path.parent() {
            command.current_dir(dir);
        }
        no_console(&mut command);
        let mut child = command
            .spawn()
            .map_err(|e| format!("non riesco ad avviare {}: {e}", path.display()))?;
        let stdin = child.stdin.take().expect("stdin del motore");
        let stdout = child.stdout.take().expect("stdout del motore");
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut engine = Engine {
            name: file.clone(),
            file,
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            lines: Mutex::new(receiver),
        };
        let handshake = engine.handshake();
        match handshake {
            Ok(name) => {
                if let Some(name) = name {
                    engine.name = name;
                }
                Ok(engine)
            }
            Err(e) => {
                engine.close();
                Err(format!("{}: {e}", engine.file))
            }
        }
    }

    /// `uci` → `uciok`, poi `isready` → `readyok`. Restituisce il nome dichiarato dal motore.
    fn handshake(&self) -> Result<Option<String>, String> {
        let lines = self.lines.lock().unwrap();
        self.send("uci")?;
        let mut name = None;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let line = recv_until(&lines, deadline).ok_or("non risponde a `uci` (è un motore UCI?)")?;
            if let Some(n) = line.strip_prefix("id name ") {
                name = Some(n.trim().to_string());
            } else if line.trim() == "uciok" {
                break;
            }
        }
        self.send("isready")?;
        loop {
            let line = recv_until(&lines, deadline).ok_or("non risponde a `isready`")?;
            if line.trim() == "readyok" {
                return Ok(name);
            }
        }
    }

    fn send(&self, command: &str) -> Result<(), String> {
        let mut stdin = self.stdin.lock().unwrap();
        writeln!(stdin, "{command}")
            .and_then(|_| stdin.flush())
            .map_err(|_| "il motore si è chiuso".to_string())
    }

    /// Cerca la mossa migliore e restituisce il risultato in JSON.
    fn go(&self, fen: &str, moves: &str, movetime: u64) -> Result<String, String> {
        let lines = self.lines.lock().unwrap();
        while lines.try_recv().is_ok() {} // righe rimaste da prima
        if moves.is_empty() {
            self.send(&format!("position fen {fen}"))?;
        } else {
            self.send(&format!("position fen {fen} moves {moves}"))?;
        }
        self.send(&format!("go movetime {movetime}"))?;

        let mut deadline = Instant::now() + Duration::from_millis(movetime) + Duration::from_secs(20);
        let mut stopped = false;
        let mut info = Info::default();
        loop {
            match lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(line) => {
                    if line.starts_with("info ") {
                        info.update(&line);
                    } else if let Some(rest) = line.strip_prefix("bestmove") {
                        let best = rest.split_whitespace().next().unwrap_or("");
                        return Ok(info.to_json(best));
                    }
                }
                Err(RecvTimeoutError::Timeout) if !stopped => {
                    self.send("stop")?;
                    stopped = true;
                    deadline = Instant::now() + Duration::from_secs(5);
                }
                Err(RecvTimeoutError::Timeout) => return Err("il motore non risponde".into()),
                Err(RecvTimeoutError::Disconnected) => return Err("il motore si è chiuso".into()),
            }
        }
    }

    fn close(&self) {
        let _ = self.send("quit");
        let mut child = self.child.lock().unwrap();
        for _ in 0..20 {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn recv_until(lines: &Receiver<String>, deadline: Instant) -> Option<String> {
    lines.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()
}

/// L'ultima riga `info` utile (con punteggio e variante principale).
#[derive(Default)]
struct Info {
    depth: u32,
    kind: String,
    value: i64,
    pv: String,
}

impl Info {
    fn update(&mut self, line: &str) {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let (mut depth, mut score, mut pv) = (None, None, None);
        let mut i = 1;
        while i < tokens.len() {
            match tokens[i] {
                "depth" => depth = tokens.get(i + 1).and_then(|t| t.parse().ok()),
                "score" => {
                    if let (Some(kind), Some(value)) = (tokens.get(i + 1), tokens.get(i + 2)) {
                        score = value.parse().ok().map(|v| (kind.to_string(), v));
                    }
                }
                "pv" => {
                    pv = Some(tokens[i + 1..].join(" "));
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        // Solo le righe complete: le altre (currmove, ecc.) non cambiano il risultato.
        if let (Some((kind, value)), Some(pv)) = (score, pv) {
            self.depth = depth.unwrap_or(self.depth);
            self.kind = kind;
            self.value = value;
            self.pv = pv;
        }
    }

    fn to_json(&self, best: &str) -> String {
        format!(
            r#"{{"best":"{}","depth":{},"kind":"{}","value":{},"pv":"{}"}}"#,
            json_escape(best),
            self.depth,
            json_escape(&self.kind),
            self.value,
            json_escape(&self.pv)
        )
    }
}

fn current() -> Option<Arc<Engine>> {
    CURRENT.lock().unwrap().clone()
}

fn switch_engine(file: &str) {
    if let Some(old) = CURRENT.lock().unwrap().take() {
        old.close();
    }
    let path = engines_dir().join(file);
    match Engine::start(&path) {
        Ok(engine) => {
            *CURRENT.lock().unwrap() = Some(Arc::new(engine));
            ENGINE_ERROR.lock().unwrap().clear();
        }
        Err(e) => *ENGINE_ERROR.lock().unwrap() = e,
    }
}

/// `motori/` accanto all'eseguibile o in una cartella sopra (così funziona anche
/// lanciando `target/release/acies-gui.exe`); altrimenti quella nella cartella corrente.
fn engines_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        for dir in exe.ancestors().skip(1).take(4) {
            let candidate = dir.join("motori");
            if candidate.is_dir() {
                return candidate;
            }
        }
    }
    PathBuf::from("motori")
}

/// I motori disponibili, dal più recente.
fn list_engines() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(engines_dir()) else {
        return Vec::new();
    };
    let mut found: Vec<(SystemTime, String)> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let ok = if cfg!(windows) {
                name.to_lowercase().ends_with(".exe")
            } else {
                !name.contains('.')
            };
            let modified = e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
            ok.then_some((modified, name))
        })
        .collect();
    found.sort_by_key(|e| std::cmp::Reverse(e.0));
    found.into_iter().map(|(_, name)| name).collect()
}

fn engines_json() -> String {
    let list: Vec<String> = list_engines().iter().map(|n| format!("\"{}\"", json_escape(n))).collect();
    let (file, name) = match current() {
        Some(e) => (e.file.clone(), e.name.clone()),
        None => (String::new(), String::new()),
    };
    format!(
        r#"{{"current":"{}","name":"{}","list":[{}],"error":"{}"}}"#,
        json_escape(&file),
        json_escape(&name),
        list.join(","),
        json_escape(&ENGINE_ERROR.lock().unwrap())
    )
}

// ---------------------------------------------------------------------------
// HTTP minimale
// ---------------------------------------------------------------------------

struct Request {
    method: String,
    path: String,
    host: String,
    origin: Option<String>,
    body: String,
}

fn read_request(stream: &mut TcpStream) -> Option<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if data.len() > 64 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&data[..header_end]).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let (mut host, mut origin, mut length) = (String::new(), None, 0usize);
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "host" => host = value.to_string(),
                "origin" => origin = Some(value.to_string()),
                "content-length" => length = value.parse().ok()?,
                _ => {}
            }
        }
    }
    if length > 64 * 1024 {
        return None;
    }
    let mut body = data[header_end..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&buf[..n]);
    }
    body.truncate(length);
    Some(Request { method, path, host, origin, body: String::from_utf8_lossy(&body).into_owned() })
}

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn json_error(message: &str) -> String {
    format!(r#"{{"error":"{}"}}"#, json_escape(message))
}

fn handle(mut stream: TcpStream) {
    let Some(req) = read_request(&mut stream) else { return };

    // Solo la nostra pagina: niente richieste da altri siti aperti nel browser.
    let local = [format!("127.0.0.1:{PORT}"), format!("localhost:{PORT}")];
    let host_ok = local.contains(&req.host);
    let origin_ok = req.origin.as_ref().is_none_or(|o| local.iter().any(|l| *o == format!("http://{l}")));
    if !host_ok || !origin_ok {
        respond(&mut stream, "403 Forbidden", "text/plain", "vietato");
        return;
    }

    let json = "application/json; charset=utf-8";
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") => respond(&mut stream, "200 OK", "text/html; charset=utf-8", PAGE),
        ("GET", "/api/engines") => respond(&mut stream, "200 OK", json, &engines_json()),
        ("POST", "/api/engine") => {
            let file = req.body.trim();
            if list_engines().iter().any(|n| n == file) {
                switch_engine(file);
            }
            respond(&mut stream, "200 OK", json, &engines_json());
        }
        ("POST", "/api/go") => {
            let body = match go_request(&req.body) {
                Ok(result) => result,
                Err(e) => json_error(&e),
            };
            respond(&mut stream, "200 OK", json, &body);
        }
        ("POST", "/api/stop") => {
            if let Some(engine) = current() {
                let _ = engine.send("stop");
            }
            respond(&mut stream, "200 OK", json, "{}");
        }
        ("POST", "/api/newgame") => {
            if let Some(engine) = current() {
                let _ = engine.send("ucinewgame");
            }
            respond(&mut stream, "200 OK", json, "{}");
        }
        ("GET", "/api/alive") => keep_alive(stream),
        _ => respond(&mut stream, "404 Not Found", "text/plain", "non trovato"),
    }
}

/// Corpo: tre righe, `FEN`, mosse UCI separate da spazi (anche nessuna), millisecondi.
fn go_request(body: &str) -> Result<String, String> {
    let mut lines = body.lines();
    let fen = lines.next().unwrap_or("").trim();
    let moves = lines.next().unwrap_or("").trim();
    let movetime: u64 = lines.next().unwrap_or("").trim().parse().map_err(|_| "tempo non valido")?;
    // Niente caratteri strani verso il motore (soprattutto a capo).
    let fen_ok = !fen.is_empty() && fen.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | ' ' | '-'));
    let moves_ok = moves.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ');
    if !fen_ok || !moves_ok {
        return Err("posizione non valida".into());
    }
    let engine = current().ok_or("nessun motore caricato: mettine uno nella cartella motori")?;
    engine.go(fen, moves, movetime.clamp(10, 600_000))
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Tiene aperta la connessione della pagina (un EventSource che non riceve mai nulla)
/// finché il browser non la chiude.
fn keep_alive(mut stream: TcpStream) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\n\r\n: ok\n\n";
    if stream.write_all(head.as_bytes()).is_err() || stream.set_read_timeout(None).is_err() {
        return;
    }
    OPEN_PAGES.fetch_add(1, Ordering::SeqCst);
    let mut buf = [0u8; 256];
    while matches!(stream.read(&mut buf), Ok(n) if n > 0) {}
    OPEN_PAGES.fetch_sub(1, Ordering::SeqCst);
    // Un ricaricamento della pagina si riconnette subito: aspettiamo un attimo prima di uscire.
    exit_if_unused(Duration::from_secs(3));
}

fn exit_if_unused(after: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(after);
        if OPEN_PAGES.load(Ordering::SeqCst) == 0 {
            if let Some(engine) = CURRENT.lock().unwrap().take() {
                engine.close();
            }
            std::process::exit(0);
        }
    });
}

// ---------------------------------------------------------------------------
// Finestra
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn no_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn no_console(_: &mut Command) {}

/// Apre la pagina: con Edge in modalità app se c'è, altrimenti col browser predefinito.
fn open_window() {
    // `--senza-finestra`: solo il server (comodo per provarlo da un altro browser).
    if std::env::args().any(|a| a == "--senza-finestra") {
        return;
    }
    let url = format!("http://127.0.0.1:{PORT}/");
    if cfg!(windows) {
        let edge = ["ProgramFiles(x86)", "ProgramFiles"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|dir| PathBuf::from(dir).join(r"Microsoft\Edge\Application\msedge.exe"))
            .find(|p| p.is_file());
        let mut command = match edge {
            Some(edge) => {
                let mut c = Command::new(edge);
                c.arg(format!("--app={url}")).arg("--window-size=1040,760");
                c
            }
            None => {
                let mut c = Command::new("cmd");
                c.args(["/C", "start", "", &url]);
                c
            }
        };
        no_console(&mut command);
        let _ = command.spawn();
    } else {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = Command::new(opener).arg(&url).spawn();
    }
}
