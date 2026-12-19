//! I pezzi: disegni SVG nostri (assets/pieces), trasformati in texture alla dimensione
//! delle case. Si ridisegnano solo quando cambia la dimensione della scacchiera.

use std::collections::HashMap;

use eframe::egui;
use resvg::{tiny_skia, usvg};

use crate::chess::{Color, Kind, Piece};

fn source(kind: Kind) -> &'static str {
    match kind {
        Kind::King => include_str!("../assets/pieces/k.svg"),
        Kind::Queen => include_str!("../assets/pieces/q.svg"),
        Kind::Rook => include_str!("../assets/pieces/r.svg"),
        Kind::Bishop => include_str!("../assets/pieces/b.svg"),
        Kind::Knight => include_str!("../assets/pieces/n.svg"),
        Kind::Pawn => include_str!("../assets/pieces/p.svg"),
    }
}

/// Riempimento, contorno e dettagli: bianchi chiari con bordo scuro, neri scuri con dettagli chiari.
fn tree(piece: Piece) -> usvg::Tree {
    let (fill, stroke, detail) = match piece.color {
        Color::White => ("#fbfaf7", "#1c1c1c", "#1c1c1c"),
        Color::Black => ("#2a2a2a", "#0d0d0d", "#e6e6e6"),
    };
    let svg = source(piece.kind).replace("{FILL}", fill).replace("{STROKE}", stroke).replace("{DETAIL}", detail);
    usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).expect("SVG del pezzo")
}

/// Pixel RGBA (alfa premoltiplicato) del disegno a `px` × `px`.
fn render(tree: &usvg::Tree, px: u32) -> Vec<u8> {
    let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("dimensione valida");
    let scale = px as f32 / tree.size().width();
    resvg::render(tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.take()
}

pub struct PieceSet {
    trees: Vec<(Piece, usvg::Tree)>,
    px: u32,
    textures: HashMap<Piece, egui::TextureHandle>,
}

impl PieceSet {
    pub fn new() -> PieceSet {
        let mut trees = Vec::new();
        for color in [Color::White, Color::Black] {
            for kind in Kind::ALL {
                let piece = Piece::new(color, kind);
                trees.push((piece, tree(piece)));
            }
        }
        PieceSet { trees, px: 0, textures: HashMap::new() }
    }

    /// Prepara le texture per case di `px` pixel (arrotondati, per non ridisegnare a ogni pixel).
    pub fn prepare(&mut self, ctx: &egui::Context, px: f32) {
        let px = ((px / 8.0).round() as u32 * 8).clamp(16, 512);
        if px == self.px {
            return;
        }
        self.px = px;
        for (piece, tree) in &self.trees {
            let image = egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], &render(tree, px));
            let name = format!("{:?}{:?}", piece.color, piece.kind);
            self.textures.insert(*piece, ctx.load_texture(name, image, egui::TextureOptions::LINEAR));
        }
    }

    pub fn texture(&self, piece: Piece) -> egui::TextureId {
        self.textures[&piece].id()
    }
}

/// Icona della finestra: il cavallo bianco.
pub fn window_icon() -> egui::IconData {
    let px = 64;
    let mut rgba = render(&tree(Piece::new(Color::White, Kind::Knight)), px);
    // L'icona vuole l'alfa non premoltiplicato.
    for p in rgba.as_chunks_mut::<4>().0 {
        if let Some(a) = std::num::NonZeroU32::new(p[3] as u32) {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a.get() / 2) / a).min(255) as u8;
            }
        }
    }
    egui::IconData { rgba, width: px, height: px }
}
