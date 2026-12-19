# acies-gui

A small desktop chessboard for playing against a UCI chess engine, or for setting up a
position and seeing what the engine would play there.

I wrote it to try out Acies, the engine I'm working on, but any UCI engine will do.

## Download

Get the zip from [Releases](../../releases), unzip it wherever you like and copy an
engine into the `engines` folder next to `acies-gui.exe`. Then start `acies-gui.exe`.

It's Windows only for now. The exe isn't signed, so SmartScreen may complain the first
time you run it ("More info", then "Run anyway").

## Using it

- Choose who the bot plays (White, Black or nobody) and how long it thinks per move.
- Drag a piece to move it, or click the piece and then the square.
- **Bot's move** asks the engine what it would play in the current position. You get an
  arrow on the board, the evaluation and the line it expects. **Play this move** plays it.
- With the bot set to *nobody* you move both sides yourself, which is what I use for
  analysis.
- Paste a FEN and hit **Load**, or use **Edit position** to place pieces by hand
  (right-click empties a square).
- The bar to the left of the board shows who's better.

Every `.exe` in `engines/` shows up in the engine list. To try a new build, drop it in
there, press **Refresh** and pick it. Your last choice is saved in `acies-gui.ini`.

## Resource use

The window only redraws when something changes, so CPU stays at zero while you think.
It takes about 70 MB of RAM, most of it the OpenGL driver. The engine only works while
it's searching.

## Building

```
cargo build --release
```

That's all on the `x86_64-pc-windows-msvc` toolchain. On `windows-gnu` rustc also needs
`dlltool` from MinGW-w64, for example in `.cargo/config.toml`:

```toml
[build]
rustflags = ["-C", "dlltool=C:\\path\\to\\mingw64\\bin\\dlltool.exe"]
```

Pushing a `v*` tag makes GitHub Actions build the Windows zip and attach it to a release.

## Code

- `src/chess.rs`: move generation, FEN, SAN and game-end checks, tested with perft.
- `src/engine.rs`: starts the engine as a child process and talks UCI to it.
- `src/pieces.rs`: renders the piece drawings in `assets/pieces`, made for this project.
- `src/main.rs`: window, board and side panel.
