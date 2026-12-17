# Acies GUI

Una scacchiera minimale per giocare contro [Acies](https://github.com/CesareilGiulio/acies)
(o qualsiasi motore UCI) e per chiedergli la sua mossa in una posizione a scelta.

- **Un solo eseguibile da ~430 KB, zero dipendenze** (solo la libreria standard di Rust).
- **Consumo ~0 da fermo**: il programma e il motore restano in attesa finché non chiedi una mossa.
- La scacchiera si apre in una finestra di Edge in modalità app (o nel browser predefinito).
  Chiudendo la finestra si chiudono anche il programma e il motore.

## Avvio

```powershell
cargo build --release
Copy-Item ..\acies\target\release\acies.exe motori\
.\target\release\acies-gui.exe
```

## Cosa si può fare

- **Giocare**: scegli se il bot gioca il bianco o il nero e quanti secondi pensa per mossa,
  poi *Nuova partita*. Si muove cliccando il pezzo e poi la casa d'arrivo.
- **Analizzare**: con *Il bot gioca: nessuno* muovi tu entrambi i colori; *Mossa del bot*
  mostra con una freccia la mossa che sceglierebbe, la valutazione e la linea prevista.
  *Gioca questa mossa* la esegue.
- **Proporre posizioni**: incolla una FEN e premi *Carica*, oppure *Modifica posizione*
  per sistemare i pezzi a mano (tasto destro cancella).
- *Indietro* annulla (contro il bot torna alla tua mossa), *Gira* ruota la scacchiera,
  *Stop* fa rispondere subito il bot con la mossa migliore trovata fin lì.

## Caricare un modello nuovo

La rete di Acies è dentro l'eseguibile, quindi ogni modello è un `.exe`:

```powershell
Copy-Item ..\acies\target\release\acies.exe motori\acies-rete5.exe
```

Poi premi ⟳ accanto alla tendina *Motore* e sceglilo. All'avvio viene caricato il file
più recente della cartella `motori/` (o l'ultimo scelto). Funziona con qualsiasi motore UCI.

## Come è fatto

- `src/main.rs`: piccolo server HTTP su `127.0.0.1:47123` che parla UCI col motore
  (`position fen … moves …` + `go movetime …`) e accetta richieste solo dalla propria pagina.
- `src/index.html`: la pagina, incorporata nell'eseguibile; contiene anche le regole degli
  scacchi (mosse legali, scacco matto, stallo, patte) scritte da zero in JavaScript.

`acies-gui.exe --senza-finestra` avvia solo il server, da aprire a mano su
<http://127.0.0.1:47123/>.
