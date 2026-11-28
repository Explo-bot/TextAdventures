//! Versione del programma e informazioni mostrate da `/info`.

use crate::sessione::URL_PROGETTO;
use crate::tr;

/// Numero di versione (`Cargo.toml`).
pub const VERSIONE: &str = env!("CARGO_PKG_VERSION");
/// Numero di build, crescente a ogni pacchetto (file `BUILD`).
pub const BUILD: &str = env!("AVVENTURA_BUILD");
/// Data di compilazione (`AAAA-MM-GG`).
pub const DATA: &str = env!("AVVENTURA_DATA");
/// Versione e build, per esempio `0.2.0 (build 1)`.
pub const ESTESA: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (build ",
    env!("AVVENTURA_BUILD"),
    ")"
);

/// Testo di `/info` nella lingua dell'interfaccia.
pub fn testo_info() -> String {
    let sistema = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    let descrizione = tr!(
        "Motore per avventure testuali narrate da un modello AI.",
        "Engine for text adventures narrated by an AI model.",
        "Moteur d'aventures textuelles racontées par un modèle d'IA.",
        "Motor de aventuras de texto narradas por un modelo de IA.",
        "Engine für Textabenteuer, erzählt von einem KI-Modell."
    );
    let versione = tr!("Versione", "Version", "Version", "Versión", "Version");
    let compilato = tr!(
        "Compilato il",
        "Built on",
        "Compilé le",
        "Compilado el",
        "Erstellt am"
    );
    let codice = tr!(
        "Codice open source",
        "Open source code",
        "Code open source",
        "Código abierto",
        "Quellcode (Open Source)"
    );
    format!(
        "Avventura\n{descrizione}\n\n{versione}: {ESTESA}\n{compilato}: {DATA} ({sistema})\n\
         {codice}: {URL_PROGETTO}"
    )
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn informazioni() {
        let t = testo_info();
        assert!(
            t.contains(VERSIONE) && t.contains(&format!("(build {BUILD})")),
            "{t}"
        );
        assert!(t.contains(DATA) && t.contains(URL_PROGETTO), "{t}");
    }
}
