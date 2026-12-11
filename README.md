# StreamLite per LG webOS 2018

Client non ufficiale compatibile con gli addon Stremio: **core Rust nativo ARMv7, routine Assembly ARM e interfaccia ES5 senza framework**. Il player è quello della TV. Il motore BitTorrent Rust si avvia su richiesta e il video viene decodificato dal player della TV.

Fork di [LiteStream / webos-legacy-stremio](https://github.com/SinanKulen/webos-legacy-stremio), commit di partenza `3474601`. Non è un fork del motore ufficiale Stremio. La licenza MIT e i crediti originali sono conservati.

## Installazione

Scarica l’[IPK standalone con supporto torrent](https://github.com/devaxto/Stream4ioLiteForLG/raw/refs/heads/main/downloads/v1.3.0-webos2018-standalone/org.streamlite.webos_1.3.0_all.ipk). I [checksum SHA-256](downloads/v1.3.0-webos2018-standalone/SHA256SUMS) e i risultati della verifica sono nella stessa cartella. La [release 1.3.0 originale](https://github.com/devaxto/Stream4ioLiteForLG/releases/tag/v1.3.0-webos2018) è disponibile su GitHub.

La build con supporto torrent produce `dist/org.streamlite.webos_1.3.0_all.ipk`. Contiene il core **ARMv7**: il suffisso `all` è prodotto dal packager per l’app web con servizio JS e non indica compatibilità con altre CPU.

1. Sulla TV installa **Developer Mode** dallo store LG; accedi con il tuo account sviluppatore LG gratuito e abilita **Dev Mode Status** e **Key Server**.
2. Sul computer installa [webOS Dev Manager](https://github.com/webosbrew/dev-manager-desktop), aggiungi la TV usando IP e passphrase mostrati da Developer Mode.
3. In **Apps → Install**, seleziona il file `.ipk`. Avvia **StreamLite** sulla TV.
4. Accedi con il tuo account Stremio, sul quale devono essere già configurati gli addon. Le chiavi TMDB e OMDb sono facoltative e si inseriscono in **Impostazioni**.
5. In **Impostazioni**, la riga in basso indica **Rust nativo ARM + Assembly ARM** se il servizio è attivo. Il tasto blu mostra il log diagnostico. Se il firmware impedisce l’avvio del servizio viene usato il fallback ES5 e lo stato lo segnala.

Developer Mode ha una scadenza: rinnovala prima che termini per conservare le app installate. Non serve il root.

## Cosa include

- Login Stremio e lettura degli addon e della libreria; ricerca, film, serie ed episodi.
- Interfaccia italiana; preferenza per audio italiano e sottotitoli italiani, poi inglesi.
- Analisi sorgenti, normalizzazione cataloghi e parsing SRT/VTT eseguiti dal core Rust tramite un piccolo servizio Luna compatibile con Node 0.12.
- Routine Assembly ARMv7 per convertire le lettere ASCII in minuscolo durante l’analisi. Non richiede NEON e preserva i byte UTF-8. Esiste anche il percorso Rust equivalente.
- Lista personale e avanzamento salvati localmente; seek raggruppato dopo 900 ms; rilascio del video e dei timer all’uscita.

## Limiti per ridurre il consumo

| Risorsa | Limite |
|---|---:|
| Righe per schermata | 6 |
| Titoli per riga | 48 |
| Sorgenti complessive | 120 |
| Cache TMDB / OMDb | 24 elementi ciascuna |
| Richiesta al core / risposta dal servizio | 2 MiB |
| Cue sottotitoli | 10.000 |
| Worker Rust simultanei | 1, termina dopo ogni richiesta |
| Torrent simultanei | 1 |
| File video scaricato nella cache | 2 GiB |
| Budget pacchetto IPK con torrent | 5 MiB |
| Budget motore torrent ARM | 8 MiB |
| Budget binario Rust statico | 600 KiB |

Le schermate di catalogo vengono rilasciate al cambio di scheda. I poster vengono caricati vicino alla porzione visibile e scaricati quando lontani. Sfondi, loghi, gallerie cast, animazioni e filtri grafici sono rimossi. Il timer dei sottotitoli esiste solo quando ci sono sottotitoli attivi.

**Rust e Assembly non garantiscono automaticamente meno RAM o maggiore velocità.** Il core nativo aumenta il peso rispetto alla variante solo ES5; i budget e i limiti sopra sono controllati, mentre RAM totale e fluidità vanno misurate sulla TV.

## Compatibilità e riproduzione

L’interfaccia è limitata a ES5 per Chromium 38/53, usati da webOS 3.x/4.x. Il core è un eseguibile Linux ARMv7 hard-float con musl 1.2.3 collegata staticamente, così non dipende dalla versione di glibc della TV.

Il numero fornito, “3.16”, non identifica da solo modello e versione della piattaforma. **Questa build non è ancora stata provata sulla TV fisica**: restano da verificare l’avvio del servizio nel firmware esatto e i codec del televisore. Un browser moderno e QEMU non sostituiscono questa prova.

Il player accetta link HTTP/HTTPS diretti restituiti dagli addon e può aprire sorgenti BitTorrent v1 tramite il motore Rust incluso. H.264 con AAC/AC3 a bitrate moderato è il punto di partenza consigliato. Le sorgenti pesanti vengono nascoste inizialmente; **Mostra tutte** le rende visibili. È un filtro prudente basato sulle descrizioni, non una verifica dei codec hardware. La selezione delle tracce audio dipende da `video.audioTracks`.

### Riprodurre torrent sulla TV

Installa l’IPK completo e seleziona una sorgente con il tag **Torrent**. Il servizio webOS avvia il worker ARMv7, cerca i peer tramite tracker o DHT e passa il file al player della TV su un indirizzo HTTP locale. Per gli episodi usa l’indice file fornito dall’addon. Quando manca l’indice, seleziona il video più grande tra i formati riconosciuti.

Il worker gestisce un video alla volta, fino a 2 GiB, e usa un singolo file nella cache privata del servizio. Conserva i pezzi del video scelto, inclusi gli eventuali frammenti adiacenti necessari a verificarli. L’upload verso i peer è limitato a 512 KiB/s. Verifica lo spazio disponibile prima di iniziare. Uscendo dal player, passando a un’altra app o chiudendo StreamLite, il servizio chiude il worker e rimuove la cache. Servono peer attivi e un formato riproducibile dalla LG.

La lista personale e i nuovi progressi sono locali e non vengono sincronizzati verso Stremio. L’app non include addon o contenuti.

## Build riproducibile

Su Linux servono Node/npm, Python 3.10+, Rust tramite rustup, `make`, Perl, GNU binutils e la toolchain GCC ARM hard-float per ottenere `libatomic.a`. Si può indicare la directory che contiene la libreria con `STREAMLITE_ARM_LIB_DIR`.

```sh
npm ci
cd native
rustup show    # installa la toolchain e il target fissati in rust-toolchain.toml
cargo fetch --locked
rustup component add rustfmt clippy
cd ..
rustup default 1.85.1
python -m pip install ziglang==0.14.1 -r tests/requirements.txt
python -m playwright install chromium
npm run verify
```

`npm run build` produce l’IPK con core Rust/Assembly e motore torrent ARM. `npm run build:web` produce una variante senza servizio nativo in `dist/web-only/`. Entrambe le build distribuiscono una configurazione senza chiavi personali; `app/config.js` non viene incluso.

Per compilare il core senza Assembly:

```sh
cd native
cargo build --locked --release --target armv7-unknown-linux-musleabihf
```

La build del pacchetto usa esplicitamente `--features arm-asm`. `opt-level=z`, LTO, una sola unità di compilazione, simboli rimossi e `panic=abort` limitano il peso del binario.

## Verifiche

- Test Rust di codec, italiano, cataloghi, sottotitoli e limiti; eseguiti anche con **QEMU ARM e Assembly attivo**.
- Verifica Assembly su tutti i 256 byte e tutte le lunghezze di slice 0–256, inclusi i byte sentinella.
- Test del servizio con il binario Rust reale: protocollo, errore di avvio, dimensioni e concorrenza.
- Test Playwright con API simulate, sia in fallback sia con il binario Rust reale dietro un ponte Luna simulato: telecomando, Magic Remote, focus, sorgenti, audio, sottotitoli, seek, episodi, pulizia e logout. Il video è simulato: non prova la decodifica hardware.
- Parsing ES5 di tutti i file distribuiti; controllo dell’IPK reale, del tipo ELF ARM statico, dei permessi di esecuzione, delle licenze, dei budget e della corrispondenza coi sorgenti.

`dist/verification.json` contiene dimensioni e SHA-256. Lo stato dettagliato delle prove è in [docs/VERIFICA.md](docs/VERIFICA.md).

## Struttura e licenza

```text
app/                  interfaccia ES5 e player HTML5 della TV
native/               core Rust, Assembly ARM e lockfile Cargo
service/              ponte Luna → worker nativi, senza shell
torrent/              worker BitTorrent e server video HTTP locale
scripts/              build, verifica ES5, licenze e verifica IPK
tests/                test browser e servizio; video e API simulati
```

[MIT](LICENSE), copyright originale Sinan Kulen. I componenti Rust e musl mantengono le rispettive licenze, incluse nel pacchetto. Progetto indipendente, non affiliato con Stremio o LG.
