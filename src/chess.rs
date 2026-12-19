//! Regole degli scacchi, quanto basta alla GUI: mosse legali, FEN, notazione, fine partita.
//!
//! Case 0..63: indice = traversa * 8 + colonna, a1 = 0, h8 = 63.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Color {
    White,
    Black,
}

impl Color {
    pub fn other(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::King, Kind::Queen, Kind::Rook, Kind::Bishop, Kind::Knight, Kind::Pawn];

    fn letter(self) -> char {
        match self {
            Kind::Pawn => 'p',
            Kind::Knight => 'n',
            Kind::Bishop => 'b',
            Kind::Rook => 'r',
            Kind::Queen => 'q',
            Kind::King => 'k',
        }
    }

    fn from_letter(c: char) -> Option<Kind> {
        Some(match c.to_ascii_lowercase() {
            'p' => Kind::Pawn,
            'n' => Kind::Knight,
            'b' => Kind::Bishop,
            'r' => Kind::Rook,
            'q' => Kind::Queen,
            'k' => Kind::King,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Piece {
    pub color: Color,
    pub kind: Kind,
}

impl Piece {
    pub fn new(color: Color, kind: Kind) -> Piece {
        Piece { color, kind }
    }

    fn to_char(self) -> char {
        let c = self.kind.letter();
        if self.color == Color::White { c.to_ascii_uppercase() } else { c }
    }

    fn from_char(c: char) -> Option<Piece> {
        let color = if c.is_ascii_uppercase() { Color::White } else { Color::Black };
        Kind::from_letter(c).map(|kind| Piece { color, kind })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Move {
    pub from: usize,
    pub to: usize,
    pub promo: Option<Kind>,
    pub en_passant: bool,
    pub castle: bool,
}

impl Move {
    fn new(from: usize, to: usize) -> Move {
        Move { from, to, promo: None, en_passant: false, castle: false }
    }

    pub fn uci(&self) -> String {
        let mut s = square_name(self.from) + &square_name(self.to);
        if let Some(k) = self.promo {
            s.push(k.letter());
        }
        s
    }
}

pub const fn file(s: usize) -> usize {
    s & 7
}

pub const fn rank(s: usize) -> usize {
    s >> 3
}

pub fn square_name(s: usize) -> String {
    format!("{}{}", (b'a' + file(s) as u8) as char, rank(s) + 1)
}

fn parse_square(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() != 2 || !(b'a'..=b'h').contains(&b[0]) || !(b'1'..=b'8').contains(&b[1]) {
        return None;
    }
    Some((b[1] - b'1') as usize * 8 + (b[0] - b'a') as usize)
}

const KNIGHT: [(i32, i32); 8] = [(1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2)];
const KING: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
const ORTHO: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const DIAG: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

/// La casa spostata di (df, dr), se è sulla scacchiera.
fn offset(s: usize, df: i32, dr: i32) -> Option<usize> {
    let f = file(s) as i32 + df;
    let r = rank(s) as i32 + dr;
    ((0..8).contains(&f) && (0..8).contains(&r)).then(|| (r * 8 + f) as usize)
}

// Diritti di arrocco.
const WK: u8 = 1;
const WQ: u8 = 2;
const BK: u8 = 4;
const BQ: u8 = 8;

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Position {
    pub board: [Option<Piece>; 64],
    pub turn: Color,
    castling: u8,
    ep: Option<usize>,
    pub halfmove: u32,
    pub fullmove: u32,
}

impl Position {
    pub fn startpos() -> Position {
        Position::from_fen(START_FEN).expect("FEN iniziale")
    }

    /// Una posizione con i pezzi dati: arrocchi dedotti dalla posizione di re e torri.
    pub fn from_board(board: [Option<Piece>; 64], turn: Color) -> Result<Position, String> {
        let mut pos = Position { board, turn, castling: WK | WQ | BK | BQ, ep: None, halfmove: 0, fullmove: 1 };
        pos.fix_castling();
        pos.check_valid()?;
        Ok(pos)
    }

    pub fn from_fen(fen: &str) -> Result<Position, String> {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        let rows: Vec<&str> = parts.first().copied().unwrap_or("").split('/').collect();
        if rows.len() != 8 {
            return Err("servono 8 traverse separate da /".into());
        }
        let mut board = [None; 64];
        for (i, row) in rows.iter().enumerate() {
            let r = 7 - i;
            let mut f = 0;
            for c in row.chars() {
                if let Some(n) = c.to_digit(10).filter(|n| (1..=8).contains(n)) {
                    f += n as usize;
                } else if let Some(p) = Piece::from_char(c).filter(|_| f < 8) {
                    board[r * 8 + f] = Some(p);
                    f += 1;
                } else {
                    return Err(format!("carattere non valido: {c}"));
                }
            }
            if f != 8 {
                return Err(format!("la traversa {} non ha 8 case", r + 1));
            }
        }
        let turn = match parts.get(1).copied().unwrap_or("w") {
            "w" => Color::White,
            "b" => Color::Black,
            _ => return Err("il tratto deve essere w o b".into()),
        };
        let mut castling = 0;
        for c in parts.get(2).copied().unwrap_or("-").chars() {
            castling |= match c {
                'K' => WK,
                'Q' => WQ,
                'k' => BK,
                'q' => BQ,
                _ => 0,
            };
        }
        let ep = parts.get(3).and_then(|s| parse_square(s)).filter(|&s| rank(s) == 2 || rank(s) == 5);
        let mut pos = Position {
            board,
            turn,
            castling,
            ep,
            halfmove: parts.get(4).and_then(|s| s.parse().ok()).unwrap_or(0),
            fullmove: parts.get(5).and_then(|s| s.parse().ok()).unwrap_or(1).max(1),
        };
        pos.fix_castling();
        pos.check_valid()?;
        Ok(pos)
    }

    pub fn fen(&self) -> String {
        let mut rows = Vec::new();
        for r in (0..8).rev() {
            let mut row = String::new();
            let mut empty = 0;
            for f in 0..8 {
                match self.board[r * 8 + f] {
                    None => empty += 1,
                    Some(p) => {
                        if empty > 0 {
                            row += &empty.to_string();
                            empty = 0;
                        }
                        row.push(p.to_char());
                    }
                }
            }
            if empty > 0 {
                row += &empty.to_string();
            }
            rows.push(row);
        }
        let mut castling: String =
            [(WK, 'K'), (WQ, 'Q'), (BK, 'k'), (BQ, 'q')].iter().filter(|(b, _)| self.castling & b != 0).map(|(_, c)| *c).collect();
        if castling.is_empty() {
            castling = "-".into();
        }
        format!(
            "{} {} {} {} {} {}",
            rows.join("/"),
            if self.turn == Color::White { "w" } else { "b" },
            castling,
            self.ep.map(square_name).unwrap_or_else(|| "-".into()),
            self.halfmove,
            self.fullmove
        )
    }

    /// Toglie gli arrocchi impossibili (re o torre non nella casa iniziale).
    fn fix_castling(&mut self) {
        let is = |s: usize, c: Color, k: Kind| self.board[s] == Some(Piece::new(c, k));
        let wk = is(4, Color::White, Kind::King);
        let bk = is(60, Color::Black, Kind::King);
        let ok = [
            (WK, wk && is(7, Color::White, Kind::Rook)),
            (WQ, wk && is(0, Color::White, Kind::Rook)),
            (BK, bk && is(63, Color::Black, Kind::Rook)),
            (BQ, bk && is(56, Color::Black, Kind::Rook)),
        ];
        for (bit, fine) in ok {
            if !fine {
                self.castling &= !bit;
            }
        }
    }

    fn check_valid(&self) -> Result<(), String> {
        for c in [Color::White, Color::Black] {
            let kings = self.board.iter().filter(|&&p| p == Some(Piece::new(c, Kind::King))).count();
            if kings != 1 {
                return Err("serve esattamente un re per parte".into());
            }
        }
        for f in 0..8 {
            for s in [f, 56 + f] {
                if matches!(self.board[s], Some(Piece { kind: Kind::Pawn, .. })) {
                    return Err("non ci possono essere pedoni sulla prima o sull'ottava traversa".into());
                }
            }
        }
        let them = self.turn.other();
        if self.attacked(self.king_square(them), self.turn) {
            return Err("il re di chi non muove è sotto scacco".into());
        }
        Ok(())
    }

    pub fn king_square(&self, c: Color) -> usize {
        self.board.iter().position(|&p| p == Some(Piece::new(c, Kind::King))).unwrap_or(0)
    }

    fn is(&self, s: Option<usize>, c: Color, kinds: &[Kind]) -> bool {
        matches!(s.and_then(|s| self.board[s]), Some(p) if p.color == c && kinds.contains(&p.kind))
    }

    /// La casa `s` è attaccata da pezzi del colore `by`?
    pub fn attacked(&self, s: usize, by: Color) -> bool {
        let back = if by == Color::White { -1 } else { 1 };
        if self.is(offset(s, -1, back), by, &[Kind::Pawn]) || self.is(offset(s, 1, back), by, &[Kind::Pawn]) {
            return true;
        }
        if KNIGHT.iter().any(|&(df, dr)| self.is(offset(s, df, dr), by, &[Kind::Knight])) {
            return true;
        }
        if KING.iter().any(|&(df, dr)| self.is(offset(s, df, dr), by, &[Kind::King])) {
            return true;
        }
        let slide = |dirs: &[(i32, i32)], kinds: &[Kind]| {
            dirs.iter().any(|&(df, dr)| {
                let mut t = s;
                while let Some(n) = offset(t, df, dr) {
                    if self.board[n].is_some() {
                        return self.is(Some(n), by, kinds);
                    }
                    t = n;
                }
                false
            })
        };
        slide(&ORTHO, &[Kind::Rook, Kind::Queen]) || slide(&DIAG, &[Kind::Bishop, Kind::Queen])
    }

    pub fn in_check(&self) -> bool {
        self.attacked(self.king_square(self.turn), self.turn.other())
    }

    fn pseudo_moves(&self) -> Vec<Move> {
        let us = self.turn;
        let them = us.other();
        let mut out = Vec::with_capacity(64);
        for s in 0..64 {
            let Some(p) = self.board[s].filter(|p| p.color == us) else { continue };
            match p.kind {
                Kind::Pawn => {
                    let dir = if us == Color::White { 1 } else { -1 };
                    let last = if us == Color::White { 7 } else { 0 };
                    let home = if us == Color::White { 1 } else { 6 };
                    let push = |out: &mut Vec<Move>, to: usize| {
                        if rank(to) == last {
                            for k in [Kind::Queen, Kind::Rook, Kind::Bishop, Kind::Knight] {
                                out.push(Move { promo: Some(k), ..Move::new(s, to) });
                            }
                        } else {
                            out.push(Move::new(s, to));
                        }
                    };
                    if let Some(one) = offset(s, 0, dir).filter(|&t| self.board[t].is_none()) {
                        push(&mut out, one);
                        if rank(s) == home
                            && let Some(two) = offset(one, 0, dir).filter(|&t| self.board[t].is_none())
                        {
                            out.push(Move::new(s, two));
                        }
                    }
                    for df in [-1, 1] {
                        let Some(to) = offset(s, df, dir) else { continue };
                        if self.is(Some(to), them, &Kind::ALL) {
                            push(&mut out, to);
                        } else if self.ep == Some(to) {
                            out.push(Move { en_passant: true, ..Move::new(s, to) });
                        }
                    }
                }
                Kind::Knight | Kind::King => {
                    let steps = if p.kind == Kind::Knight { &KNIGHT } else { &KING };
                    for &(df, dr) in steps {
                        if let Some(to) = offset(s, df, dr)
                            && !self.is(Some(to), us, &Kind::ALL)
                        {
                            out.push(Move::new(s, to));
                        }
                    }
                    if p.kind == Kind::King {
                        self.castling_moves(s, &mut out);
                    }
                }
                _ => {
                    let dirs: &[(i32, i32)] = match p.kind {
                        Kind::Rook => &ORTHO,
                        Kind::Bishop => &DIAG,
                        _ => &[(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)],
                    };
                    for &(df, dr) in dirs {
                        let mut t = s;
                        while let Some(to) = offset(t, df, dr) {
                            match self.board[to] {
                                None => out.push(Move::new(s, to)),
                                Some(q) => {
                                    if q.color == them {
                                        out.push(Move::new(s, to));
                                    }
                                    break;
                                }
                            }
                            t = to;
                        }
                    }
                }
            }
        }
        out
    }

    fn castling_moves(&self, s: usize, out: &mut Vec<Move>) {
        let us = self.turn;
        let them = us.other();
        let (base, short, long) = if us == Color::White { (0, WK, WQ) } else { (56, BK, BQ) };
        if s != base + 4 || self.attacked(s, them) {
            return;
        }
        let empty = |sq: &[usize]| sq.iter().all(|&x| self.board[x].is_none());
        let safe = |sq: &[usize]| sq.iter().all(|&x| !self.attacked(x, them));
        if self.castling & short != 0 && empty(&[base + 5, base + 6]) && safe(&[base + 5, base + 6]) {
            out.push(Move { castle: true, ..Move::new(s, base + 6) });
        }
        if self.castling & long != 0 && empty(&[base + 1, base + 2, base + 3]) && safe(&[base + 3, base + 2]) {
            out.push(Move { castle: true, ..Move::new(s, base + 2) });
        }
    }

    pub fn apply(&self, m: Move) -> Position {
        let mut n = self.clone();
        let p = self.board[m.from].expect("pezzo da muovere");
        let captured = self.board[m.to].is_some() || m.en_passant;
        n.board[m.to] = Some(m.promo.map(|k| Piece::new(p.color, k)).unwrap_or(p));
        n.board[m.from] = None;
        if m.en_passant {
            let behind = if p.color == Color::White { m.to - 8 } else { m.to + 8 };
            n.board[behind] = None;
        }
        if m.castle {
            let base = m.from - 4;
            let (rook_from, rook_to) = if m.to == base + 6 { (base + 7, base + 5) } else { (base, base + 3) };
            n.board[rook_to] = n.board[rook_from].take();
        }
        if p.kind == Kind::King {
            n.castling &= if p.color == Color::White { !(WK | WQ) } else { !(BK | BQ) };
        }
        for (sq, bit) in [(0, WQ), (7, WK), (56, BQ), (63, BK)] {
            if m.from == sq || m.to == sq {
                n.castling &= !bit;
            }
        }
        n.ep = (p.kind == Kind::Pawn && m.from.abs_diff(m.to) == 16).then(|| (m.from + m.to) / 2);
        n.halfmove = if p.kind == Kind::Pawn || captured { 0 } else { self.halfmove + 1 };
        if self.turn == Color::Black {
            n.fullmove += 1;
        }
        n.turn = self.turn.other();
        n
    }

    pub fn legal_moves(&self) -> Vec<Move> {
        self.pseudo_moves()
            .into_iter()
            .filter(|&m| {
                let n = self.apply(m);
                !n.attacked(n.king_square(self.turn), n.turn)
            })
            .collect()
    }

    pub fn find_uci(&self, uci: &str) -> Option<Move> {
        self.legal_moves().into_iter().find(|m| m.uci() == uci)
    }

    /// Notazione algebrica: Nf3, exd5, O-O, e8=Q+
    pub fn san(&self, m: Move) -> String {
        let p = self.board[m.from].expect("pezzo");
        let mut s = if m.castle {
            if file(m.to) == 6 { "O-O".into() } else { "O-O-O".into() }
        } else if p.kind == Kind::Pawn {
            let mut s = String::new();
            if self.board[m.to].is_some() || m.en_passant {
                s.push((b'a' + file(m.from) as u8) as char);
                s.push('x');
            }
            s += &square_name(m.to);
            if let Some(k) = m.promo {
                s.push('=');
                s.push(k.letter().to_ascii_uppercase());
            }
            s
        } else {
            let rivals: Vec<Move> = self
                .legal_moves()
                .into_iter()
                .filter(|o| o.to == m.to && o.from != m.from && self.board[o.from] == Some(p))
                .collect();
            let mut s = String::from(p.kind.letter().to_ascii_uppercase());
            if !rivals.is_empty() {
                if !rivals.iter().any(|o| file(o.from) == file(m.from)) {
                    s.push((b'a' + file(m.from) as u8) as char);
                } else if !rivals.iter().any(|o| rank(o.from) == rank(m.from)) {
                    s += &(rank(m.from) + 1).to_string();
                } else {
                    s += &square_name(m.from);
                }
            }
            if self.board[m.to].is_some() {
                s.push('x');
            }
            s + &square_name(m.to)
        };
        let n = self.apply(m);
        if n.in_check() {
            s.push(if n.legal_moves().is_empty() { '#' } else { '+' });
        }
        s
    }

    /// Ciò che conta per la ripetizione (l'en passant solo se si può davvero catturare).
    pub fn repetition_key(&self) -> (Vec<Option<Piece>>, Color, u8, Option<usize>) {
        let ep = self.ep.filter(|_| self.legal_moves().iter().any(|m| m.en_passant));
        (self.board.to_vec(), self.turn, self.castling, ep)
    }

    pub fn insufficient_material(&self) -> bool {
        let rest: Vec<Kind> = self.board.iter().flatten().map(|p| p.kind).filter(|&k| k != Kind::King).collect();
        rest.is_empty() || (rest.len() == 1 && matches!(rest[0], Kind::Knight | Kind::Bishop))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perft(pos: &Position, depth: u32) -> u64 {
        if depth == 0 {
            return 1;
        }
        pos.legal_moves().into_iter().map(|m| perft(&pos.apply(m), depth - 1)).sum()
    }

    #[test]
    fn perft_posizioni_note() {
        let cases = [
            (START_FEN, 4, 197_281),
            ("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1", 3, 97_862),
            ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 4, 43_238),
            ("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1", 3, 9_467),
        ];
        for (fen, depth, nodes) in cases {
            assert_eq!(perft(&Position::from_fen(fen).unwrap(), depth), nodes, "{fen}");
        }
    }

    #[test]
    fn fen_andata_e_ritorno() {
        let fen = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 3 17";
        assert_eq!(Position::from_fen(fen).unwrap().fen(), fen);
    }

    #[test]
    fn notazione() {
        let pos = Position::from_fen("6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1").unwrap();
        assert_eq!(pos.san(pos.find_uci("a1a8").unwrap()), "Ra8#");
        let pos = Position::from_fen("8/P7/8/8/8/8/6k1/4K3 w - - 0 1").unwrap();
        assert_eq!(pos.san(pos.find_uci("a7a8q").unwrap()), "a8=Q+");
    }
}
