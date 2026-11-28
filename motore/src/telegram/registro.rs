//! Registro dei giocatori per il comando amministratore `/players`: nome e
//! accessi (`<utente>/profilo.json`) più le avventure giocate, lette dagli
//! stati e dai salvataggi già presenti nella cartella di ogni utente.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use super::api::{Api, Utente, escape_html};
use super::bot::Accesso;
use crate::avventura::Avventura;
use crate::salvataggi::GestoreSalvataggi;
use crate::stato::{Esito, PercorsiPartita, Stato, adesso, scrivi_json_atomico};
use crate::tr;
use crate::validazione_statica::valida_cartella;

/// Nome del file con i dati anagrafici, nella cartella dell'utente.
pub const FILE_PROFILO: &str = "profilo.json";

/// Contenuto di `profilo.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Profilo {
    /// Nome.
    #[serde(default)]
    pub nome: String,
    /// Cognome.
    #[serde(default)]
    pub cognome: Option<String>,
    /// Nome utente Telegram (senza `@`).
    #[serde(default)]
    pub username: Option<String>,
    /// Primo messaggio visto dal bot.
    #[serde(default)]
    pub primo_accesso: Option<DateTime<FixedOffset>>,
    /// Ultimo messaggio o pulsante.
    #[serde(default)]
    pub ultimo_accesso: Option<DateTime<FixedOffset>>,
}

fn leggi_profilo(cartella_utente: &Path) -> Option<Profilo> {
    let testo = fs::read_to_string(cartella_utente.join(FILE_PROFILO)).ok()?;
    serde_json::from_str(&testo).ok()
}

fn scrivi_profilo(cartella_utente: &Path, profilo: &Profilo) {
    if let Err(e) = scrivi_json_atomico(&cartella_utente.join(FILE_PROFILO), profilo) {
        warn!(errore = %e, "profilo.json non salvato");
    }
}

/// Aggiorna nome e ultimo accesso di un utente ammesso.
pub fn annota(cartella_partite: &Path, utente: &Utente) {
    let cartella = cartella_partite.join(utente.id.to_string());
    let mut profilo = leggi_profilo(&cartella).unwrap_or_default();
    let ora = adesso();
    profilo.nome = utente.first_name.clone();
    profilo.cognome = utente.last_name.clone();
    profilo.username = utente.username.clone();
    profilo.primo_accesso.get_or_insert(ora);
    profilo.ultimo_accesso = Some(ora);
    scrivi_profilo(&cartella, &profilo);
}

/// Ciò che serve per comporre il rapporto.
pub struct Contesto<'a> {
    /// Client dell'API (per il nome di chi non ha ancora un profilo).
    pub api: &'a Api,
    /// Regole di accesso.
    pub accesso: &'a Accesso,
    /// Cartella delle avventure.
    pub cartella_avventure: &'a Path,
    /// `partite/telegram`.
    pub cartella_partite: &'a Path,
}

/// Ultima partita di un utente in un'avventura.
struct Giocata {
    titolo: String,
    stanza: Option<String>,
    turno: Option<u32>,
    punteggio: i64,
    esito: Esito,
    quando: Option<DateTime<FixedOffset>>,
    salvataggi: Vec<String>,
}

struct Giocatore {
    id: i64,
    profilo: Profilo,
    giocate: Vec<Giocata>,
}

impl Giocatore {
    /// Momento più recente di attività (accesso o partita).
    fn attivita(&self) -> Option<DateTime<FixedOffset>> {
        let partite = self.giocate.iter().filter_map(|g| g.quando).max();
        self.profilo.ultimo_accesso.max(partite)
    }
}

fn data(d: DateTime<FixedOffset>) -> String {
    d.format("%d/%m/%Y %H:%M").to_string()
}

/// Avventure già lette, per id (`None` = rimossa o non valida).
type Avventure = HashMap<String, Option<Avventura>>;

fn avventura<'a>(cache: &'a mut Avventure, cartella: &Path, id: &str) -> Option<&'a Avventura> {
    cache
        .entry(id.to_string())
        .or_insert_with(|| valida_cartella(&cartella.join(id)).avventura)
        .as_ref()
}

/// Avventure con uno stato o un salvataggio, dalla più recente.
fn giocate(
    cache: &mut Avventure,
    cartella_avventure: &Path,
    cartella_utente: &Path,
) -> Vec<Giocata> {
    let Ok(voci) = fs::read_dir(cartella_utente) else {
        return Vec::new();
    };
    let mut elenco = Vec::new();
    for voce in voci.filter_map(|v| v.ok()).filter(|v| v.path().is_dir()) {
        let id = voce.file_name().to_string_lossy().to_string();
        let percorsi = PercorsiPartita::nuovi(cartella_utente, &id);
        let stato = Stato::carica(&percorsi.stato())
            .map_err(|e| debug!(errore = %e, "stato non letto"))
            .ok();
        let salvati = GestoreSalvataggi::nuovo(percorsi, &id).elenca();
        if stato.is_none() && salvati.is_empty() {
            continue;
        }
        let a = avventura(cache, cartella_avventure, &id);
        let nome_stanza = |s: &str| a.map_or_else(|| s.to_string(), |a| a.nome_stanza(s));
        let salvataggi = salvati
            .iter()
            .filter_map(|s| {
                let r = s.riepilogo.as_ref()?;
                let (nome, turno, stanza) = (&s.nome, r.turno, nome_stanza(&r.stanza));
                let quando = s.aggiornato_il.map(data).unwrap_or_default();
                Some(tr!(
                    format!("{nome}: turno {turno}, {stanza}, {quando}"),
                    format!("{nome}: turn {turno}, {stanza}, {quando}"),
                    format!("{nome} : tour {turno}, {stanza}, {quando}"),
                    format!("{nome}: turno {turno}, {stanza}, {quando}"),
                    format!("{nome}: Zug {turno}, {stanza}, {quando}")
                ))
            })
            .collect();
        elenco.push(Giocata {
            titolo: a.map_or_else(|| id.clone(), |a| a.titolo()),
            stanza: stato.as_ref().map(|s| nome_stanza(&s.stanza_corrente)),
            turno: stato.as_ref().map(|s| s.turno),
            punteggio: stato.as_ref().map_or(0, |s| s.punteggio),
            esito: stato.as_ref().map_or(Esito::InCorso, |s| s.esito),
            quando: stato
                .as_ref()
                .map(|s| s.aggiornato_il)
                .or_else(|| salvati.iter().filter_map(|s| s.aggiornato_il).max()),
            salvataggi,
        });
    }
    elenco.sort_by(|a, b| {
        b.quando
            .cmp(&a.quando)
            .then_with(|| a.titolo.cmp(&b.titolo))
    });
    elenco
}

/// Nome di chi non ha scritto da quando esiste `profilo.json`: si chiede a
/// Telegram e si conserva (senza date di accesso).
fn profilo_da_telegram(api: &Api, cartella_utente: &Path, id: i64) -> Profilo {
    match api.get_chat(id) {
        Ok(c) => {
            let profilo = Profilo {
                nome: c.first_name.unwrap_or_default(),
                cognome: c.last_name,
                username: c.username,
                ..Default::default()
            };
            if !profilo.nome.is_empty() {
                scrivi_profilo(cartella_utente, &profilo);
            }
            profilo
        }
        Err(e) => {
            debug!(utente = id, errore = %e, "getChat non riuscita");
            Profilo::default()
        }
    }
}

/// Utenti ammessi più chi ha una cartella di partite (per esempio revocati).
fn identificativi(c: &Contesto) -> BTreeSet<i64> {
    let mut ids: BTreeSet<i64> = c.accesso.elenco().into_iter().collect();
    if let Ok(voci) = fs::read_dir(c.cartella_partite) {
        ids.extend(
            voci.filter_map(|v| v.ok())
                .filter(|v| v.path().is_dir())
                .filter_map(|v| v.file_name().to_string_lossy().parse::<i64>().ok()),
        );
    }
    ids
}

fn ruolo(accesso: &Accesso, id: i64) -> &'static str {
    if accesso.amministratore(id) {
        tr!(
            "amministratore",
            "administrator",
            "administrateur",
            "administrador",
            "Administrator"
        )
    } else if accesso.ammesso(id) {
        tr!("giocatore", "player", "joueur", "jugador", "Spieler")
    } else if accesso.revocato(id) {
        tr!("revocato", "revoked", "révoqué", "revocado", "gesperrt")
    } else {
        tr!(
            "non più ammesso",
            "no longer allowed",
            "plus autorisé",
            "ya no autorizado",
            "nicht mehr zugelassen"
        )
    }
}

fn testo_giocata(g: &Giocata) -> String {
    let mut parti = Vec::new();
    if let Some(stanza) = &g.stanza {
        parti.push(escape_html(stanza));
    }
    if let Some(t) = g.turno {
        parti.push(tr!(
            format!("turno {t}"),
            format!("turn {t}"),
            format!("tour {t}"),
            format!("turno {t}"),
            format!("Zug {t}")
        ));
        let p = g.punteggio;
        parti.push(tr!(
            format!("punteggio {p}"),
            format!("score {p}"),
            format!("score {p}"),
            format!("puntuación {p}"),
            format!("Punkte {p}")
        ));
        parti.push(
            match g.esito {
                Esito::InCorso => tr!("in corso", "in progress", "en cours", "en curso", "läuft"),
                Esito::Vittoria => tr!("vinta", "won", "gagnée", "ganada", "gewonnen"),
                Esito::Sconfitta => tr!("persa", "lost", "perdue", "perdida", "verloren"),
            }
            .to_string(),
        );
    }
    let quando = g.quando.map(data).unwrap_or_else(|| "—".into());
    let mut t = format!("• <b>{}</b> — {quando}", escape_html(&g.titolo));
    if !parti.is_empty() {
        t.push_str(&format!("\n   {}", parti.join(" · ")));
    }
    for s in &g.salvataggi {
        t.push_str(&format!("\n   💾 {}", escape_html(s)));
    }
    t
}

fn testo_giocatore(accesso: &Accesso, g: &Giocatore) -> String {
    let p = &g.profilo;
    let mut nome = p.nome.clone();
    if let Some(c) = &p.cognome {
        nome = format!("{nome} {c}").trim().to_string();
    }
    if nome.is_empty() {
        nome = tr!(
            "(nome non disponibile)",
            "(name not available)",
            "(nom non disponible)",
            "(nombre no disponible)",
            "(Name nicht verfügbar)"
        )
        .to_string();
    }
    let mut t = format!("👤 <b>{}</b>", escape_html(&nome));
    if let Some(u) = &p.username {
        t.push_str(&format!(" @{}", escape_html(u)));
    }
    t.push_str(&format!("\nID {} · {}", g.id, ruolo(accesso, g.id)));
    if let Some(l) = p.ultimo_accesso {
        let d = data(l);
        t.push('\n');
        t.push_str(&tr!(
            format!("Ultimo accesso: {d}"),
            format!("Last seen: {d}"),
            format!("Dernier accès : {d}"),
            format!("Último acceso: {d}"),
            format!("Zuletzt aktiv: {d}")
        ));
    }
    if let Some(l) = p.primo_accesso {
        let d = data(l);
        t.push('\n');
        t.push_str(&tr!(
            format!("Registrato dal: {d}"),
            format!("Known since: {d}"),
            format!("Connu depuis : {d}"),
            format!("Registrado desde: {d}"),
            format!("Bekannt seit: {d}")
        ));
    }
    if g.giocate.is_empty() {
        t.push('\n');
        t.push_str(tr!(
            "<i>Nessuna avventura giocata.</i>",
            "<i>No adventure played.</i>",
            "<i>Aucune aventure jouée.</i>",
            "<i>Ninguna aventura jugada.</i>",
            "<i>Noch kein Abenteuer gespielt.</i>"
        ));
    }
    for giocata in &g.giocate {
        t.push('\n');
        t.push_str(&testo_giocata(giocata));
    }
    t
}

/// Testo HTML di `/players` (tutti) o `/players ID`, dal più attivo di recente.
/// Ogni tag si apre e si chiude sulla stessa riga: il testo si può dividere.
pub fn rapporto(c: &Contesto, solo: Option<i64>) -> String {
    let mut ids = identificativi(c);
    if let Some(id) = solo {
        if !ids.contains(&id) {
            return tr!(
                format!("<i>Nessun utente registrato con ID {id}.</i>"),
                format!("<i>No registered user with ID {id}.</i>"),
                format!("<i>Aucun utilisateur enregistré avec l'identifiant {id}.</i>"),
                format!("<i>Ningún usuario registrado con ID {id}.</i>"),
                format!("<i>Kein registrierter Benutzer mit ID {id}.</i>")
            );
        }
        ids = BTreeSet::from([id]);
    }
    let mut cache = Avventure::new();
    let mut giocatori: Vec<Giocatore> = ids
        .into_iter()
        .map(|id| {
            let cartella = c.cartella_partite.join(id.to_string());
            let giocate = giocate(&mut cache, c.cartella_avventure, &cartella);
            let profilo = leggi_profilo(&cartella)
                .unwrap_or_else(|| profilo_da_telegram(c.api, &cartella, id));
            Giocatore {
                id,
                profilo,
                giocate,
            }
        })
        .collect();
    giocatori.sort_by(|a, b| b.attivita().cmp(&a.attivita()).then(a.id.cmp(&b.id)));

    let n = giocatori.len();
    let titolo = tr!(
        format!("Utenti registrati: {n}"),
        format!("Registered users: {n}"),
        format!("Utilisateurs enregistrés : {n}"),
        format!("Usuarios registrados: {n}"),
        format!("Registrierte Benutzer: {n}")
    );
    let mut t = if solo.is_some() {
        String::new()
    } else {
        format!("<b>{titolo}</b>\n\n")
    };
    let blocchi: Vec<String> = giocatori
        .iter()
        .map(|g| testo_giocatore(c.accesso, g))
        .collect();
    t.push_str(&blocchi.join("\n\n"));
    t
}
