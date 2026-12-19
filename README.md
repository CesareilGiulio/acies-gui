# Acies GUI

Una scacchiera minimale, in una finestra nativa, per giocare contro
[Acies](https://github.com/CesareilGiulio/acies) (o qualsiasi motore UCI) e per chiedergli
la sua mossa in una posizione a scelta.

- **Finestra nativa** (Rust + egui), niente browser.
- **Da ferma non consuma CPU**: si ridisegna solo quando clicchi o quando il motore risponde.
- Pezzi disegnati da zero (`assets/pieces`, SVG), grandi e ben contrastati.

## Avvio

```powershell
cargo build --release
Copy-Item ..\acies\target\release\acies.exe motori\
.\target\release\acies-gui.exe
```

Con la toolchain Rust `windows-gnu` serve `dlltool` di MinGW-w64 (per esempio
`winget install BrechtSanders.WinLibs.POSIX.UCRT`), indicato in un `.cargo/config.toml`
locale (non in git):

```toml
[build]
rustflags = ["-C", "dlltool=C:\\percorso\\di\\mingw64\\bin\\dlltool.exe"]
```

## Cosa si può fare

- **Giocare**: scegli se il bot gioca il bianco o il nero e quanti secondi pensa per mossa,
  poi *Nuova partita*. Si muove trascinando il pezzo o cliccando pezzo e casa d'arrivo.
- **Analizzare**: con *Il bot gioca: nessuno* muovi tu entrambi i colori; *Mossa del bot*
  mostra con una freccia la mossa che sceglierebbe, la valutazione e la linea prevista.
  *Gioca questa mossa* la esegue.
- **Proporre posizioni**: incolla una FEN e premi *Carica*, oppure *Modifica posizione*
  per sistemare i pezzi a mano (tasto destro cancella).
- *Indietro* annulla (contro il bot torna alla tua mossa), *Gira* ruota la scacchiera,
  *Stop* fa rispondere subito il bot con la mossa migliore trovata fin lì.
- La barra a sinistra della scacchiera mostra chi sta meglio.

## Caricare un modello nuovo

La rete di Acies è dentro l'eseguibile, quindi ogni modello è un `.exe`:

```powershell
Copy-Item ..\acies\target\release\acies.exe motori\acies-rete5.exe
```

Poi premi *Aggiorna* accanto alla tendina *Motore* e sceglilo. All'avvio viene caricato
l'ultimo scelto (o il più recente della cartella `motori/`). Funziona con qualsiasi motore UCI.

## Come è fatto

- `src/chess.rs`: regole degli scacchi scritte da zero (mosse legali, FEN, notazione,
  matto, stallo, patte), verificate con perft.
- `src/engine.rs`: il motore come processo figlio, in UCI (`position fen … moves …` +
  `go movetime …`); un thread legge le sue righe e sveglia la finestra.
- `src/pieces.rs`: i pezzi SVG trasformati in immagini alla dimensione delle case.
- `src/main.rs`: finestra, scacchiera e pannello.

Le preferenze (motore, colore del bot, secondi) stanno in `acies-gui.ini`.
