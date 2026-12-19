//! Il motore UCI: un processo figlio con cui si parla per righe di testo.
//!
//! Un thread legge l'output del motore e lo passa alla finestra (svegliandola);
//! quando il motore non pensa, tutto è fermo in attesa.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Score {
    /// Centesimi di pedone dal punto di vista di chi muove.
    Cp(i32),
    /// Matto in N mosse (negativo: chi muove subisce matto).
    Mate(i32),
}

#[derive(Clone, Debug)]
pub struct Info {
    pub depth: u32,
    pub score: Score,
    pub pv: Vec<String>,
}

pub enum Update {
    Info(Info),
    BestMove(String),
    Died,
}

enum Line {
    Name(String),
    UciOk,
    ReadyOk,
    Info(Info),
    BestMove(String),
}

pub struct Engine {
    pub file: String,
    pub name: String,
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<Line>,
    /// Quante risposte `bestmove` di ricerche annullate vanno ancora scartate.
    discard: u32,
    searching: bool,
}

impl Engine {
    pub fn start(path: &Path, wake: impl Fn() + Send + 'static) -> Result<Engine, String> {
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut command = Command::new(path);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(dir) = path.parent() {
            command.current_dir(dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|e| format!("non riesco ad avviare {file}: {e}"))?;
        let stdin = child.stdin.take().expect("stdin del motore");
        let stdout = child.stdout.take().expect("stdout del motore");
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(parsed) = parse_line(&line) {
                    if sender.send(parsed).is_err() {
                        break;
                    }
                    wake();
                }
            }
            wake(); // il canale si chiude: la finestra se ne accorge
        });
        let mut engine = Engine { name: file.clone(), file, child, stdin, lines, discard: 0, searching: false };
        if let Err(e) = engine.handshake() {
            return Err(format!("{}: {e}", engine.file));
        }
        Ok(engine)
    }

    fn handshake(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        self.send("uci");
        loop {
            match self.recv_until(deadline)? {
                Line::Name(n) => self.name = n,
                Line::UciOk => break,
                _ => {}
            }
        }
        self.send("isready");
        while !matches!(self.recv_until(deadline)?, Line::ReadyOk) {}
        Ok(())
    }

    fn recv_until(&self, deadline: Instant) -> Result<Line, String> {
        match self.lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) => Ok(line),
            Err(RecvTimeoutError::Timeout) => Err("non risponde (è un motore UCI?)".into()),
            Err(RecvTimeoutError::Disconnected) => Err("si è chiuso subito (è un motore UCI?)".into()),
        }
    }

    fn send(&mut self, command: &str) {
        let _ = writeln!(self.stdin, "{command}").and_then(|_| self.stdin.flush());
    }

    /// Avvia una ricerca: `fen` è la posizione di partenza, `moves` le mosse giocate da lì.
    pub fn go(&mut self, fen: &str, moves: &[String], movetime_ms: u64) {
        self.cancel();
        if moves.is_empty() {
            self.send(&format!("position fen {fen}"));
        } else {
            self.send(&format!("position fen {fen} moves {}", moves.join(" ")));
        }
        self.send(&format!("go movetime {movetime_ms}"));
        self.searching = true;
    }

    /// Annulla la ricerca in corso: la sua risposta verrà ignorata.
    pub fn cancel(&mut self) {
        if self.searching {
            self.send("stop");
            self.discard += 1;
            self.searching = false;
        }
    }

    /// Ferma la ricerca ma ne tiene la risposta (la mossa migliore trovata fin qui).
    pub fn stop_now(&mut self) {
        if self.searching {
            self.send("stop");
        }
    }

    pub fn new_game(&mut self) {
        self.cancel();
        self.send("ucinewgame");
    }

    /// Le novità arrivate dal motore dall'ultima chiamata.
    pub fn poll(&mut self) -> Vec<Update> {
        let mut out = Vec::new();
        loop {
            match self.lines.try_recv() {
                Ok(Line::Info(info)) if self.discard == 0 => out.push(Update::Info(info)),
                Ok(Line::BestMove(m)) => {
                    if self.discard > 0 {
                        self.discard -= 1;
                    } else {
                        self.searching = false;
                        out.push(Update::BestMove(m));
                    }
                }
                Ok(_) => {}
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    out.push(Update::Died);
                    break;
                }
            }
        }
        out
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.send("quit");
        for _ in 0..20 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn parse_line(line: &str) -> Option<Line> {
    let line = line.trim();
    if let Some(name) = line.strip_prefix("id name ") {
        return Some(Line::Name(name.trim().to_string()));
    }
    match line {
        "uciok" => return Some(Line::UciOk),
        "readyok" => return Some(Line::ReadyOk),
        _ => {}
    }
    if let Some(rest) = line.strip_prefix("bestmove") {
        return Some(Line::BestMove(rest.split_whitespace().next().unwrap_or("").to_string()));
    }
    let rest = line.strip_prefix("info ")?;
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    let (mut depth, mut score, mut pv) = (0, None, None);
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            "depth" => depth = tokens.get(i + 1).and_then(|t| t.parse().ok()).unwrap_or(0),
            "score" => {
                let value = tokens.get(i + 2).and_then(|t| t.parse().ok());
                score = match (tokens.get(i + 1).copied(), value) {
                    (Some("cp"), Some(v)) => Some(Score::Cp(v)),
                    (Some("mate"), Some(v)) => Some(Score::Mate(v)),
                    _ => None,
                };
            }
            "pv" => {
                pv = Some(tokens[i + 1..].iter().map(|s| s.to_string()).collect());
                break;
            }
            _ => {}
        }
        i += 1;
    }
    // Solo le righe complete (punteggio e variante): le altre non cambiano il risultato.
    Some(Line::Info(Info { depth, score: score?, pv: pv? }))
}

/// `motori/` accanto all'eseguibile o in una cartella sopra (così funziona anche
/// lanciando `target/release/acies-gui.exe`); altrimenti quella nella cartella corrente.
pub fn engines_dir() -> PathBuf {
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
pub fn list_engines() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(engines_dir()) else {
        return Vec::new();
    };
    let mut found: Vec<(SystemTime, String)> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let ok = if cfg!(windows) { name.to_lowercase().ends_with(".exe") } else { !name.contains('.') };
            let modified = e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
            ok.then_some((modified, name))
        })
        .collect();
    found.sort_by_key(|e| std::cmp::Reverse(e.0));
    found.into_iter().map(|(_, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parla davvero col primo motore di `motori/` (se c'è): handshake, ricerca, annullamento.
    #[test]
    fn ricerca_con_il_motore() {
        let Some(file) = list_engines().into_iter().next() else { return };
        let mut engine = Engine::start(&engines_dir().join(file), || {}).expect("avvio");
        assert!(!engine.name.is_empty());
        let fen = crate::chess::START_FEN;
        // Una ricerca annullata non deve dare risposta; quella dopo sì.
        engine.go(fen, &[], 5_000);
        engine.go(fen, &["e2e4".into()], 200);
        let deadline = Instant::now() + Duration::from_secs(10);
        let (mut best, mut infos) = (None, 0);
        while best.is_none() && Instant::now() < deadline {
            for u in engine.poll() {
                match u {
                    Update::Info(_) => infos += 1,
                    Update::BestMove(m) => best = Some(m),
                    Update::Died => panic!("motore chiuso"),
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let best = best.expect("bestmove");
        let after_e4 = crate::chess::Position::startpos().apply(crate::chess::Position::startpos().find_uci("e2e4").unwrap());
        assert!(after_e4.find_uci(&best).is_some(), "mossa del nero non legale: {best}");
        assert!(infos > 0);
    }
}
