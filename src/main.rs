//! Acies GUI: una scacchiera minimale per giocare contro un motore UCI o chiedergli
//! la sua mossa in una posizione qualsiasi.
//!
//! La finestra (egui) si ridisegna solo quando succede qualcosa: un clic, un movimento
//! del mouse sulla scacchiera, una riga dal motore. Da ferma non consuma CPU.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod chess;
mod engine;
mod pieces;

use std::path::PathBuf;
use std::sync::Arc;

use chess::{Color, Kind, Move, Piece, Position, file, rank};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2, vec2};
use engine::{Engine, Info, Score, Update};
use pieces::PieceSet;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Acies")
            .with_inner_size([1060.0, 740.0])
            .with_min_inner_size([720.0, 500.0])
            .with_icon(Arc::new(pieces::window_icon())),
        ..Default::default()
    };
    eframe::run_native("Acies", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

// Colori della scacchiera.
const LIGHT: Color32 = Color32::from_rgb(240, 217, 181);
const DARK: Color32 = Color32::from_rgb(181, 136, 99);
const LAST_MOVE: Color32 = Color32::from_rgba_premultiplied(150, 151, 30, 110);
const SELECTED: Color32 = Color32::from_rgba_premultiplied(20, 85, 30, 120);
const HINT: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 60);
const ARROW: Color32 = Color32::from_rgba_premultiplied(20, 95, 180, 200);
const ERROR: Color32 = Color32::from_rgb(220, 70, 70);

#[derive(Clone, Copy, PartialEq)]
enum Bot {
    Black,
    White,
    Nobody,
}

impl Bot {
    fn color(self) -> Option<Color> {
        match self {
            Bot::White => Some(Color::White),
            Bot::Black => Some(Color::Black),
            Bot::Nobody => None,
        }
    }
}

/// Una ricerca in corso.
struct Thinking {
    ply: usize,
    autoplay: bool,
}

/// L'ultima risposta del motore.
struct Analysis {
    ply: usize,
    turn: Color,
    best: Option<Move>,
    info: Option<Info>,
    /// La mossa è già stata giocata dal bot (niente freccia, solo il commento).
    played: bool,
}

struct Editor {
    board: [Option<Piece>; 64],
    turn: Color,
    brush: Option<Piece>,
}

struct App {
    ctx: egui::Context,
    // partita
    history: Vec<Position>,
    moves: Vec<Move>,
    sans: Vec<String>,
    legal: Vec<Move>,
    status: Option<String>,
    // scacchiera
    flipped: bool,
    selected: Option<usize>,
    dragging: Option<usize>,
    promotion: Option<(usize, usize)>,
    pieces: PieceSet,
    // bot
    bot: Bot,
    seconds: f32,
    engine: Option<Engine>,
    engine_error: String,
    engines: Vec<String>,
    thinking: Option<Thinking>,
    live: Option<Info>,
    analysis: Option<Analysis>,
    // posizione
    editor: Option<Editor>,
    fen_text: String,
    message: Option<(String, bool)>,
    saved_settings: String,
}

impl App {
    fn new(ctx: &egui::Context) -> App {
        ctx.global_style_mut(|style| {
            for (text_style, font) in style.text_styles.iter_mut() {
                font.size = match text_style {
                    egui::TextStyle::Heading => 22.0,
                    egui::TextStyle::Small => 12.0,
                    _ => 15.0,
                };
            }
            style.spacing.button_padding = vec2(9.0, 4.0);
            style.spacing.item_spacing = vec2(8.0, 7.0);
        });
        let settings = Settings::load();
        let mut app = App {
            ctx: ctx.clone(),
            history: vec![Position::startpos()],
            moves: Vec::new(),
            sans: Vec::new(),
            legal: Vec::new(),
            status: None,
            flipped: settings.bot == Bot::White,
            selected: None,
            dragging: None,
            promotion: None,
            pieces: PieceSet::new(),
            bot: settings.bot,
            seconds: settings.seconds,
            engine: None,
            engine_error: String::new(),
            engines: engine::list_engines(),
            thinking: None,
            live: None,
            analysis: None,
            editor: None,
            fen_text: String::new(),
            message: None,
            saved_settings: String::new(),
        };
        let first = app.engines.iter().find(|e| **e == settings.engine).or(app.engines.first()).cloned();
        if let Some(file) = first {
            app.switch_engine(&file);
        }
        app.refresh();
        app.maybe_bot();
        app
    }

    fn current(&self) -> &Position {
        self.history.last().expect("almeno una posizione")
    }

    /// Da chiamare dopo ogni cambio di posizione.
    fn refresh(&mut self) {
        let pos = self.current().clone();
        self.legal = pos.legal_moves();
        self.selected = None;
        self.promotion = None;
        self.fen_text = pos.fen();
        let winner = if pos.turn == Color::White { "il nero" } else { "il bianco" };
        let key = pos.repetition_key();
        self.status = if self.legal.is_empty() {
            Some(if pos.in_check() { format!("Scacco matto: vince {winner}") } else { "Stallo: patta".into() })
        } else if pos.halfmove >= 100 {
            Some("Patta per la regola delle 50 mosse".into())
        } else if self.history.iter().filter(|p| p.repetition_key() == key).count() >= 3 {
            Some("Patta per triplice ripetizione".into())
        } else if pos.insufficient_material() {
            Some("Patta: materiale insufficiente".into())
        } else {
            None
        };
    }

    fn bot_to_move(&self) -> bool {
        self.bot.color() == Some(self.current().turn)
    }

    fn can_move(&self) -> bool {
        self.editor.is_none() && self.status.is_none() && !self.bot_to_move()
    }

    fn play(&mut self, m: Move, by_bot: bool) {
        self.cancel();
        let pos = self.current().clone();
        self.sans.push(pos.san(m));
        self.moves.push(m);
        self.history.push(pos.apply(m));
        if !by_bot {
            self.analysis = None;
        }
        self.refresh();
        self.maybe_bot();
    }

    fn maybe_bot(&mut self) {
        if self.editor.is_none() && self.status.is_none() && self.thinking.is_none() && self.bot_to_move() {
            self.think(true);
        }
    }

    fn think(&mut self, autoplay: bool) {
        let fen = self.history[0].fen();
        let moves: Vec<String> = self.moves.iter().map(|m| m.uci()).collect();
        let ms = (self.seconds * 1000.0).round().max(10.0) as u64;
        let Some(engine) = self.engine.as_mut() else {
            self.message = Some(("Nessun motore: copia un motore UCI nella cartella motori".into(), true));
            return;
        };
        engine.go(&fen, &moves, ms);
        self.thinking = Some(Thinking { ply: self.moves.len(), autoplay });
        self.live = None;
    }

    fn cancel(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            engine.cancel();
        }
        self.thinking = None;
        self.live = None;
    }

    fn poll_engine(&mut self) {
        let Some(engine) = self.engine.as_mut() else { return };
        for update in engine.poll() {
            match update {
                Update::Info(info) => self.live = Some(info),
                Update::BestMove(uci) => {
                    let Some(thinking) = self.thinking.take() else { continue };
                    if thinking.ply != self.moves.len() {
                        continue;
                    }
                    let pos = self.current().clone();
                    let best = pos.find_uci(&uci);
                    let autoplay = thinking.autoplay && self.bot_to_move();
                    self.analysis =
                        Some(Analysis { ply: thinking.ply, turn: pos.turn, best, info: self.live.take(), played: autoplay });
                    if let (true, Some(m)) = (autoplay, best) {
                        self.play(m, true);
                        return;
                    }
                }
                Update::Died => {
                    self.engine = None;
                    self.thinking = None;
                    self.engine_error = "il motore si è chiuso".into();
                    return;
                }
            }
        }
    }

    fn switch_engine(&mut self, file: &str) {
        self.cancel();
        self.engine = None; // chiude il precedente
        let ctx = self.ctx.clone();
        match Engine::start(&engine::engines_dir().join(file), move || ctx.request_repaint()) {
            Ok(engine) => {
                self.engine = Some(engine);
                self.engine_error.clear();
            }
            Err(e) => self.engine_error = e,
        }
    }

    fn set_position(&mut self, pos: Position) {
        self.cancel();
        self.history = vec![pos];
        self.moves.clear();
        self.sans.clear();
        self.analysis = None;
        self.refresh();
        self.maybe_bot();
    }

    fn new_game(&mut self) {
        self.cancel();
        if let Some(engine) = self.engine.as_mut() {
            engine.new_game();
        }
        self.flipped = self.bot == Bot::White;
        self.editor = None;
        self.message = None;
        self.set_position(Position::startpos());
    }

    fn undo(&mut self) {
        self.cancel();
        let pop = |app: &mut App| {
            if app.history.len() > 1 {
                app.history.pop();
                app.moves.pop();
                app.sans.pop();
            }
        };
        pop(self);
        // Contro il bot si torna alla propria mossa.
        if self.bot_to_move() {
            pop(self);
        }
        self.analysis = None;
        self.refresh();
        if self.history.len() == 1 {
            self.maybe_bot();
        }
    }

    /// Prova a muovere da `from` a `to`; con la promozione chiede il pezzo.
    fn try_move(&mut self, from: usize, to: usize) -> bool {
        let candidates: Vec<Move> = self.legal.iter().copied().filter(|m| m.from == from && m.to == to).collect();
        match candidates.len() {
            0 => false,
            1 => {
                self.play(candidates[0], false);
                true
            }
            _ => {
                self.promotion = Some((from, to));
                true
            }
        }
    }

    fn own_piece(&self, s: usize) -> bool {
        matches!(self.current().board[s], Some(p) if p.color == self.current().turn)
    }

    // -----------------------------------------------------------------------
    // Scacchiera
    // -----------------------------------------------------------------------

    fn square_rect(&self, board: Rect, s: usize) -> Rect {
        let sq = board.width() / 8.0;
        let (col, row) = if self.flipped { (7 - file(s), rank(s)) } else { (file(s), 7 - rank(s)) };
        Rect::from_min_size(board.min + vec2(col as f32 * sq, row as f32 * sq), Vec2::splat(sq))
    }

    fn square_at(&self, board: Rect, p: Pos2) -> Option<usize> {
        if !board.contains(p) {
            return None;
        }
        let sq = board.width() / 8.0;
        let col = (((p.x - board.min.x) / sq) as usize).min(7);
        let row = (((p.y - board.min.y) / sq) as usize).min(7);
        Some(if self.flipped { row * 8 + 7 - col } else { (7 - row) * 8 + col })
    }

    fn promotion_choices(&self, board: Rect) -> [(Kind, Rect); 4] {
        let sq = board.width() / 8.0;
        let size = sq * 1.1;
        let gap = sq * 0.15;
        let total = 4.0 * size + 3.0 * gap;
        let left = board.center().x - total / 2.0;
        let top = board.center().y - size / 2.0;
        let mut i = 0.0;
        [Kind::Queen, Kind::Rook, Kind::Bishop, Kind::Knight].map(|k| {
            let r = Rect::from_min_size(Pos2::new(left + i * (size + gap), top), Vec2::splat(size));
            i += 1.0;
            (k, r)
        })
    }

    fn board_input(&mut self, board: Rect, response: &egui::Response) {
        let pointer = response.interact_pointer_pos();
        let square = pointer.and_then(|p| self.square_at(board, p));
        if let Some(editor) = self.editor.as_mut() {
            if (response.clicked() || response.secondary_clicked())
                && let Some(s) = square
            {
                editor.board[s] =
                    if response.secondary_clicked() || editor.board[s] == editor.brush { None } else { editor.brush };
            }
            return;
        }
        if let Some((from, to)) = self.promotion {
            if response.clicked() {
                let p = pointer.unwrap_or_default();
                let choice = self.promotion_choices(board).into_iter().find(|(_, r)| r.contains(p)).map(|(k, _)| k);
                self.promotion = None;
                if let Some(k) = choice
                    && let Some(m) = self.legal.iter().copied().find(|m| m.from == from && m.to == to && m.promo == Some(k))
                {
                    self.play(m, false);
                }
            }
            return;
        }
        if !self.can_move() {
            self.dragging = None;
            return;
        }
        if response.drag_started() {
            let origin = self.ctx.input(|i| i.pointer.press_origin());
            if let Some(s) = origin.and_then(|p| self.square_at(board, p)).filter(|&s| self.own_piece(s)) {
                self.dragging = Some(s);
                self.selected = Some(s);
            }
        }
        if response.drag_stopped()
            && let Some(from) = self.dragging.take()
            && let Some(to) = square
            && to != from
            && !self.try_move(from, to)
        {
            self.selected = None;
        }
        if response.clicked()
            && let Some(s) = square
        {
            if let Some(from) = self.selected
                && self.try_move(from, s)
            {
                return;
            }
            self.selected = (self.own_piece(s) && self.selected != Some(s)).then_some(s);
        }
    }

    fn draw_board(&mut self, ui: &egui::Ui, board: Rect) {
        let painter = ui.painter_at(board.expand(2.0));
        let sq = board.width() / 8.0;
        self.pieces.prepare(&self.ctx, sq * self.ctx.pixels_per_point());
        let pos = self.current().clone();
        let squares = self.editor.as_ref().map(|e| e.board).unwrap_or(pos.board);
        let editing = self.editor.is_some();
        let light_square = |s: usize| (file(s) + rank(s)) % 2 == 1;

        for s in 0..64 {
            painter.rect_filled(self.square_rect(board, s), 0.0, if light_square(s) { LIGHT } else { DARK });
        }
        if !editing {
            if let Some(m) = self.moves.last() {
                for s in [m.from, m.to] {
                    painter.rect_filled(self.square_rect(board, s), 0.0, LAST_MOVE);
                }
            }
            if let Some(s) = self.selected {
                painter.rect_filled(self.square_rect(board, s), 0.0, SELECTED);
            }
            if pos.in_check() {
                let r = self.square_rect(board, pos.king_square(pos.turn));
                for (radius, alpha) in [(0.5, 50), (0.4, 80), (0.3, 120)] {
                    painter.circle_filled(r.center(), sq * radius, Color32::from_rgba_unmultiplied(230, 30, 30, alpha));
                }
            }
        }
        // Coordinate: lettere sull'ultima riga in basso, numeri sulla colonna a sinistra.
        let font = FontId::proportional((sq * 0.17).max(10.0));
        for i in 0..8 {
            let bottom = if self.flipped { 7 - i } else { i };
            let r = self.square_rect(board, bottom);
            let c = if light_square(bottom) { DARK } else { LIGHT };
            let letter = ((b'a' + file(bottom) as u8) as char).to_string();
            painter.text(r.right_bottom() + vec2(-3.0, -1.0), Align2::RIGHT_BOTTOM, letter, font.clone(), c);
            let left = if self.flipped { i * 8 + 7 } else { i * 8 };
            let r = self.square_rect(board, left);
            let c = if light_square(left) { DARK } else { LIGHT };
            painter.text(r.left_top() + vec2(3.0, 1.0), Align2::LEFT_TOP, rank(left) + 1, font.clone(), c);
        }
        // Pezzi.
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        for (s, piece) in squares.iter().enumerate() {
            let Some(piece) = piece else { continue };
            if self.dragging == Some(s) && !editing {
                continue;
            }
            let r = self.square_rect(board, s).shrink(sq * 0.03);
            painter.image(self.pieces.texture(*piece), r, uv, Color32::WHITE);
        }
        if editing {
            return;
        }
        // Mosse possibili del pezzo scelto.
        if let Some(from) = self.selected {
            for m in self.legal.iter().filter(|m| m.from == from) {
                let r = self.square_rect(board, m.to);
                if pos.board[m.to].is_some() || m.en_passant {
                    painter.circle_stroke(r.center(), sq * 0.43, Stroke::new(sq * 0.08, HINT));
                } else {
                    painter.circle_filled(r.center(), sq * 0.15, HINT);
                }
            }
        }
        // Freccia della mossa consigliata.
        if let Some(a) = &self.analysis
            && a.ply == self.moves.len()
            && !a.played
            && let Some(m) = a.best
        {
            let from = self.square_rect(board, m.from).center();
            let to = self.square_rect(board, m.to).center();
            let dir = (to - from).normalized();
            let base = to - dir * sq * 0.42;
            let side = vec2(-dir.y, dir.x) * sq * 0.24;
            painter.line_segment([from, base], Stroke::new(sq * 0.16, ARROW));
            painter.add(egui::Shape::convex_polygon(vec![to, base + side, base - side], ARROW, Stroke::NONE));
        }
        // Pezzo trascinato, sopra tutto.
        if let Some(s) = self.dragging
            && let (Some(piece), Some(p)) = (pos.board[s], ui.ctx().pointer_latest_pos())
        {
            let r = Rect::from_center_size(p, Vec2::splat(sq * 1.05));
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("trascinato"));
            ui.ctx().layer_painter(layer).image(self.pieces.texture(piece), r, uv, Color32::WHITE);
        }
        // Scelta della promozione.
        if self.promotion.is_some() {
            painter.rect_filled(board, 0.0, Color32::from_black_alpha(130));
            for (kind, r) in self.promotion_choices(board) {
                painter.rect_filled(r, sq * 0.12, LIGHT);
                painter.image(self.pieces.texture(Piece::new(pos.turn, kind)), r.shrink(sq * 0.06), uv, Color32::WHITE);
            }
        }
    }

    /// La valutazione dal punto di vista del bianco da mostrare ora: (punteggio, profondità, in corso).
    fn shown_eval(&self) -> Option<(Score, u32, bool)> {
        if self.thinking.is_some() {
            let info = self.live.as_ref()?;
            return Some((white_score(info.score, self.current().turn), info.depth, true));
        }
        let a = self.analysis.as_ref()?;
        let info = a.info.as_ref()?;
        Some((white_score(info.score, a.turn), info.depth, false))
    }

    fn draw_eval_bar(&self, ui: &egui::Ui, rect: Rect) {
        let painter = ui.painter_at(rect);
        let white_share = match self.shown_eval() {
            Some((Score::Cp(cp), _, _)) => 1.0 / (1.0 + (-(cp as f32) / 250.0).exp()),
            Some((Score::Mate(n), _, _)) => (n > 0) as u8 as f32,
            None => 0.5,
        };
        painter.rect_filled(rect, 3.0, Color32::from_gray(45));
        let h = rect.height() * white_share;
        let white = if self.flipped {
            Rect::from_min_size(rect.min, vec2(rect.width(), h))
        } else {
            Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - h), rect.max)
        };
        painter.rect_filled(white, 3.0, Color32::from_gray(235));
        painter.line_segment(
            [Pos2::new(rect.min.x, rect.center().y), Pos2::new(rect.max.x, rect.center().y)],
            Stroke::new(1.0, Color32::from_rgb(200, 60, 60)),
        );
    }

    // -----------------------------------------------------------------------
    // Pannello laterale
    // -----------------------------------------------------------------------

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.heading("Acies");
        ui.add_space(4.0);

        // Motore.
        let mut switch_to = None;
        ui.horizontal(|ui| {
            ui.label("Motore");
            let current = self.engine.as_ref().map(|e| e.file.clone()).unwrap_or_else(|| "—".into());
            egui::ComboBox::from_id_salt("motore").selected_text(&current).width(160.0).show_ui(ui, |ui| {
                for e in &self.engines {
                    if ui.selectable_label(*e == current, e).clicked() {
                        switch_to = Some(e.clone());
                    }
                }
            });
            if ui.button("Aggiorna").on_hover_text("Rileggi la cartella motori").clicked() {
                self.engines = engine::list_engines();
            }
        });
        if let Some(file) = switch_to {
            self.switch_engine(&file);
            self.maybe_bot();
        }
        if !self.engine_error.is_empty() {
            ui.colored_label(ERROR, &self.engine_error);
        } else if let Some(e) = &self.engine {
            ui.weak(format!("In uso: {}", e.name));
        } else {
            ui.colored_label(ERROR, "Copia un motore UCI (es. acies.exe) nella cartella motori e premi Aggiorna");
        }

        ui.horizontal(|ui| {
            ui.label("Il bot gioca");
            let before = self.bot;
            ui.selectable_value(&mut self.bot, Bot::Black, "il nero");
            ui.selectable_value(&mut self.bot, Bot::White, "il bianco");
            ui.selectable_value(&mut self.bot, Bot::Nobody, "nessuno");
            if self.bot != before {
                self.cancel();
                self.maybe_bot();
            }
        });
        ui.add(egui::Slider::new(&mut self.seconds, 0.1..=30.0).logarithmic(true).max_decimals(1).text("secondi a mossa"));
        if self.bot == Bot::Nobody {
            ui.weak("Analisi: muovi tu entrambi i colori e chiedi la mossa al bot.");
        }

        ui.separator();

        // Stato e comandi.
        let pos = self.current().clone();
        let status = if self.editor.is_some() {
            "Modifica della posizione".to_string()
        } else if let Some(s) = &self.status {
            s.clone()
        } else if self.thinking.is_some() {
            "Il bot pensa…".to_string()
        } else {
            let side = if pos.turn == Color::White { "Muove il bianco" } else { "Muove il nero" };
            if pos.in_check() { format!("{side} — scacco!") } else { side.to_string() }
        };
        ui.label(RichText::new(status).size(18.0).strong());

        ui.horizontal(|ui| {
            if ui.button("Nuova partita").clicked() {
                self.new_game();
            }
            if ui.add_enabled(self.editor.is_none() && self.history.len() > 1, egui::Button::new("Indietro")).clicked() {
                self.undo();
            }
            if ui.button("Gira").clicked() {
                self.flipped = !self.flipped;
            }
        });
        ui.horizontal(|ui| {
            let can_ask = self.editor.is_none() && self.status.is_none() && self.thinking.is_none() && self.engine.is_some();
            let ask = egui::Button::new(RichText::new("Mossa del bot").strong().color(Color32::WHITE))
                .fill(Color32::from_rgb(40, 100, 200));
            if ui.add_enabled(can_ask, ask).clicked() {
                self.think(false);
            }
            if ui.add_enabled(self.thinking.is_some(), egui::Button::new("Stop")).on_hover_text("Risponde subito").clicked()
                && let Some(engine) = self.engine.as_mut()
            {
                engine.stop_now();
            }
            let best = self
                .analysis
                .as_ref()
                .filter(|a| a.ply == self.moves.len() && !a.played && self.thinking.is_none() && self.editor.is_none())
                .and_then(|a| a.best);
            if let Some(m) = best
                && ui.button("Gioca questa mossa").clicked()
            {
                self.play(m, false);
            }
        });

        // Valutazione.
        if let Some((score, depth, live)) = self.shown_eval() {
            let (text, words) = describe(score);
            ui.horizontal(|ui| {
                ui.label(RichText::new(text).size(24.0).strong());
                ui.vertical(|ui| {
                    ui.label(words);
                    ui.weak(format!("profondità {depth}"));
                });
            });
            let (start, pv, prefix) = if live {
                (pos.clone(), self.live.as_ref().map(|i| i.pv.clone()).unwrap_or_default(), "Linea")
            } else {
                let a = self.analysis.as_ref().expect("analisi");
                let start = self.history.get(a.ply).cloned().unwrap_or_else(|| pos.clone());
                let pv = a.info.as_ref().map(|i| i.pv.clone()).unwrap_or_default();
                (start, pv, if a.played { "Il bot pensava" } else { "Linea" })
            };
            let line = pv_text(&start, &pv);
            if !line.is_empty() {
                ui.label(format!("{prefix}: {line}"));
            }
        }

        ui.separator();

        // Mosse giocate.
        ui.label(RichText::new("Mosse").strong());
        egui::ScrollArea::vertical()
            .id_salt("mosse")
            .max_height(140.0)
            .stick_to_bottom(true)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let text = move_list(&self.history, &self.sans);
                if text.is_empty() {
                    ui.weak("Nessuna mossa");
                } else {
                    ui.label(text);
                }
            });

        ui.separator();

        // Posizione.
        ui.label(RichText::new("Posizione (FEN)").strong());
        let fen_edit = ui.add(
            egui::TextEdit::singleline(&mut self.fen_text).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace),
        );
        let enter = fen_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            if ui.button("Carica").clicked() || enter {
                match Position::from_fen(&self.fen_text) {
                    Ok(p) => {
                        self.editor = None;
                        self.message = None;
                        self.set_position(p);
                    }
                    Err(e) => self.message = Some((format!("FEN non valida: {e}"), true)),
                }
            }
            if ui.button("Copia").clicked() {
                ui.ctx().copy_text(pos.fen());
                self.message = Some(("FEN copiata".into(), false));
            }
            if ui.add_enabled(self.editor.is_none(), egui::Button::new("Modifica posizione")).clicked() {
                self.cancel();
                self.selected = None;
                self.message = None;
                self.editor =
                    Some(Editor { board: pos.board, turn: pos.turn, brush: Some(Piece::new(Color::White, Kind::Pawn)) });
            }
        });
        if self.editor.is_some() {
            self.editor_panel(ui);
        }
        if let Some((text, error)) = &self.message {
            if *error {
                ui.colored_label(ERROR, text);
            } else {
                ui.weak(text);
            }
        }
    }

    fn editor_panel(&mut self, ui: &mut egui::Ui) {
        ui.weak("Scegli un pezzo e clicca le case. Tasto destro: cancella.");
        let size = vec2(30.0, 30.0);
        for color in [Color::White, Color::Black] {
            ui.horizontal(|ui| {
                for kind in Kind::ALL {
                    let piece = Piece::new(color, kind);
                    let texture = egui::load::SizedTexture::new(self.pieces.texture(piece), size);
                    let editor = self.editor.as_mut().expect("editor");
                    let button = egui::Button::image(egui::Image::from_texture(texture)).selected(editor.brush == Some(piece));
                    if ui.add(button).clicked() {
                        editor.brush = Some(piece);
                    }
                }
            });
        }
        let mut done = false;
        let mut cancel = false;
        let editor = self.editor.as_mut().expect("editor");
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new("Gomma").selected(editor.brush.is_none())).clicked() {
                editor.brush = None;
            }
            if ui.button("Svuota").clicked() {
                editor.board = [None; 64];
            }
            if ui.button("Iniziale").clicked() {
                editor.board = Position::startpos().board;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Muove");
            ui.selectable_value(&mut editor.turn, Color::White, "il bianco");
            ui.selectable_value(&mut editor.turn, Color::Black, "il nero");
        });
        ui.horizontal(|ui| {
            let ok = egui::Button::new(RichText::new("Fatto").strong().color(Color32::WHITE)).fill(Color32::from_rgb(40, 100, 200));
            done = ui.add(ok).clicked();
            cancel = ui.button("Annulla").clicked();
        });
        if done {
            match Position::from_board(editor.board, editor.turn) {
                Ok(p) => {
                    self.editor = None;
                    self.message = Some(("Posizione impostata".into(), false));
                    self.set_position(p);
                }
                Err(e) => self.message = Some((e, true)),
            }
        } else if cancel {
            self.editor = None;
            self.message = None;
        }
    }

    fn save_settings(&mut self) {
        let settings = Settings {
            engine: self.engine.as_ref().map(|e| e.file.clone()).unwrap_or_default(),
            bot: self.bot,
            seconds: self.seconds,
        }
        .to_text();
        if settings != self.saved_settings {
            let _ = std::fs::write(Settings::path(), &settings);
            self.saved_settings = settings;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_engine();

        egui::Panel::right("pannello").resizable(false).exact_size(330.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.side_panel(ui));
        });
        egui::CentralPanel::default_margins().show(ui, |ui| {
            let avail = ui.available_size();
            let bar = 16.0;
            let gap = 10.0;
            let size = (((avail.x - bar - gap).min(avail.y) / 8.0).floor() * 8.0).max(160.0);
            ui.horizontal(|ui| {
                let (bar_rect, _) = ui.allocate_exact_size(vec2(bar, size), Sense::hover());
                self.draw_eval_bar(ui, bar_rect);
                ui.add_space(gap - ui.spacing().item_spacing.x);
                let (board, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
                self.board_input(board, &response);
                self.draw_board(ui, board);
            });
        });

        self.save_settings();
    }
}

fn white_score(score: Score, turn: Color) -> Score {
    let sign = if turn == Color::White { 1 } else { -1 };
    match score {
        Score::Cp(v) => Score::Cp(v * sign),
        Score::Mate(n) => Score::Mate(n * sign),
    }
}

/// "+0.35" e "leggero vantaggio bianco".
fn describe(score: Score) -> (String, String) {
    match score {
        Score::Mate(n) => {
            let who = if n > 0 { "il bianco" } else { "il nero" };
            (format!("#{n}"), format!("{who} dà matto in {}", n.abs()))
        }
        Score::Cp(cp) => {
            let p = cp as f32 / 100.0;
            let side = if p > 0.0 { "bianco" } else { "nero" };
            let words = match p.abs() {
                x if x < 0.3 => "posizione pari".to_string(),
                x if x < 1.0 => format!("leggero vantaggio {side}"),
                x if x < 3.0 => format!("vantaggio {side}"),
                _ => format!("netto vantaggio {side}"),
            };
            (format!("{p:+.2}"), words)
        }
    }
}

/// Variante principale in notazione leggibile (al massimo 12 semimosse).
fn pv_text(start: &Position, pv: &[String]) -> String {
    let mut pos = start.clone();
    let mut out = Vec::new();
    for uci in pv.iter().take(12) {
        let Some(m) = pos.find_uci(uci) else { break };
        if pos.turn == Color::White {
            out.push(format!("{}.", pos.fullmove));
        } else if out.is_empty() {
            out.push(format!("{}…", pos.fullmove));
        }
        out.push(pos.san(m));
        pos = pos.apply(m);
    }
    out.join(" ")
}

fn move_list(history: &[Position], sans: &[String]) -> String {
    let mut out = String::new();
    for (i, san) in sans.iter().enumerate() {
        let pos = &history[i];
        if pos.turn == Color::White {
            out += &format!("{}. ", pos.fullmove);
        } else if i == 0 {
            out += &format!("{}… ", pos.fullmove);
        }
        out += san;
        out += "  ";
    }
    out
}

/// Preferenze ricordate fra un avvio e l'altro (file di testo accanto alla cartella motori).
struct Settings {
    engine: String,
    bot: Bot,
    seconds: f32,
}

impl Settings {
    fn path() -> PathBuf {
        let dir = engine::engines_dir();
        match dir.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.join("acies-gui.ini"),
            _ => PathBuf::from("acies-gui.ini"),
        }
    }

    fn load() -> Settings {
        let mut s = Settings { engine: String::new(), bot: Bot::Black, seconds: 1.0 };
        let text = std::fs::read_to_string(Settings::path()).unwrap_or_default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            match key.trim() {
                "motore" => s.engine = value.to_string(),
                "bot" => {
                    s.bot = match value {
                        "bianco" => Bot::White,
                        "nessuno" => Bot::Nobody,
                        _ => Bot::Black,
                    }
                }
                "secondi" => s.seconds = value.parse::<f32>().unwrap_or(1.0).clamp(0.1, 30.0),
                _ => {}
            }
        }
        s
    }

    fn to_text(&self) -> String {
        let bot = match self.bot {
            Bot::White => "bianco",
            Bot::Black => "nero",
            Bot::Nobody => "nessuno",
        };
        format!("motore={}\nbot={bot}\nsecondi={:.1}\n", self.engine, self.seconds)
    }
}
