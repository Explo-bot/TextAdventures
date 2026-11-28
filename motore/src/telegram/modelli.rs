//! Modelli AI del bot Telegram: catalogo (sezione `[ai]` e profili
//! `[profili.*]`, eventualmente ristretti da `telegram.modelli`), modello in
//! uso, cambio a caldo da parte di un amministratore e scelta salvata in
//! `modello.json`.
//!
//! Il cambio vale per tutti i giocatori, dalla richiesta AI successiva: le
//! partite in corso continuano senza interruzioni.

use std::fs;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use tracing::warn;

use super::registra;
use crate::ai::{self, Limiti, Narratore};
use crate::config::{Config, ConfigAi, Fornitore};
use crate::stato::scrivi_json_atomico;

/// Nome con cui è elencata la sezione `[ai]`.
pub const NOME_SEZIONE_AI: &str = "ai";

/// Variabili d'ambiente che sostituiscono i valori del file: valgono per la
/// configurazione di avvio, non per un modello scelto da Telegram (altrimenti
/// tutti i profili userebbero lo stesso modello, o una chiave finirebbe al
/// fornitore sbagliato).
const VARIABILI_IGNORATE: [&str; 7] = [
    "AVVENTURA_PROFILO",
    "AVVENTURA_FORNITORE",
    "AVVENTURA_BASE_URL",
    "AVVENTURA_MODELLO",
    "AVVENTURA_API_KEY",
    "AVVENTURA_CONTESTO",
    "AVVENTURA_MODELLO_GGUF",
];

/// Il modello in uso.
pub struct ModelloAttivo {
    /// Nome del profilo (o [`NOME_SEZIONE_AI`]).
    pub nome: String,
    /// Configurazione risolta.
    pub ai: ConfigAi,
    /// Client del modello.
    pub narratore: Arc<dyn Narratore>,
}

impl ModelloAttivo {
    /// Limiti che il motore deve applicare con questo modello.
    pub fn limiti(&self) -> Limiti {
        Limiti::from(&self.ai)
    }
}

/// Una voce del catalogo, per l'elenco mostrato agli amministratori.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoceModello {
    /// Nome del profilo.
    pub nome: String,
    /// «fornitore · modello» (vuoto se la configurazione non è valida).
    pub descrizione: String,
    /// Motivo per cui non è selezionabile (`None` = pronto).
    pub problema: Option<Problema>,
    /// Vero se è il modello in uso.
    pub attivo: bool,
}

/// Perché un modello non si può usare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problema {
    /// Manca la chiave API.
    ChiaveMancante,
    /// Il profilo non è valido.
    NonValido,
}

/// Esito di un cambio riuscito.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cambio {
    /// Nome del profilo ora in uso.
    pub nome: String,
    /// «fornitore · modello».
    pub descrizione: String,
    /// `host:porta` se il server non accetta connessioni (solo un avviso).
    pub irraggiungibile: Option<String>,
}

/// Errore di un cambio non riuscito (il modello in uso resta quello di prima).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroreCambio {
    /// Nome non presente nel catalogo.
    Sconosciuto,
    /// Configurazione non utilizzabile, con il motivo.
    NonUtilizzabile(String),
}

#[derive(Debug, Serialize, Deserialize)]
struct FileModello {
    profilo: String,
}

/// Catalogo dei modelli e modello in uso, condivisi da tutte le sessioni.
pub struct Modelli {
    config: Config,
    timeout: Option<u64>,
    /// Configurazione di avvio: riusata tale e quale quando la si riseleziona.
    avvio: Arc<ModelloAttivo>,
    nomi: Vec<String>,
    attivo: RwLock<Arc<ModelloAttivo>>,
    percorso: PathBuf,
}

fn descrizione_breve(ai: &ConfigAi) -> String {
    if ai.modello.is_empty() || ai.fornitore == Fornitore::Finto {
        ai.fornitore.to_string()
    } else {
        format!("{} · {}", ai.fornitore, ai.modello)
    }
}

/// `host:porta` se il server HTTP non accetta connessioni entro 3 secondi.
fn server_irraggiungibile(ai: &ConfigAi) -> Option<String> {
    if !ai.fornitore.usa_http() {
        return None;
    }
    let url = reqwest::Url::parse(&ai.base_url).ok()?;
    let host = url.host_str()?.trim_matches(['[', ']']).to_string();
    let porta = url.port_or_known_default()?;
    let attesa = Duration::from_secs(3);
    let raggiunto = (host.as_str(), porta)
        .to_socket_addrs()
        .is_ok_and(|mut a| a.any(|i| TcpStream::connect_timeout(&i, attesa).is_ok()));
    (!raggiunto).then(|| ai.host_porta())
}

impl Modelli {
    /// Costruisce il catalogo. `config.ai` e `narratore` sono quelli di avvio.
    /// Se non è `forzato` (profilo scelto da riga di comando o ambiente) si
    /// ripristina la scelta salvata in `percorso`.
    pub fn nuovo(
        config: &Config,
        narratore: Arc<dyn Narratore>,
        percorso: PathBuf,
        timeout: Option<u64>,
        forzato: bool,
    ) -> Result<Self> {
        let nome_avvio = config
            .ai
            .profilo
            .clone()
            .unwrap_or_else(|| NOME_SEZIONE_AI.to_string());
        let esiste = |n: &str| n == NOME_SEZIONE_AI || config.sorgente.profili.contains_key(n);
        let mut nomi: Vec<String> = if config.telegram.modelli.is_empty() {
            std::iter::once(NOME_SEZIONE_AI.to_string())
                .chain(
                    config
                        .sorgente
                        .profili
                        .keys()
                        .filter(|k| k.as_str() != NOME_SEZIONE_AI)
                        .cloned(),
                )
                .collect()
        } else {
            if let Some(n) = config.telegram.modelli.iter().find(|n| !esiste(n)) {
                bail!(
                    "telegram.modelli: il profilo «{n}» non esiste (usa «{NOME_SEZIONE_AI}» per \
                     la sezione [ai], oppure il nome di una sezione [profili.NOME])"
                );
            }
            let mut visti = Vec::new();
            for n in &config.telegram.modelli {
                if !visti.contains(n) {
                    visti.push(n.clone());
                }
            }
            visti
        };
        // La configurazione di avvio è sempre in elenco, per poterci tornare.
        if !nomi.contains(&nome_avvio) {
            nomi.insert(0, nome_avvio.clone());
        }
        let avvio = Arc::new(ModelloAttivo {
            nome: nome_avvio,
            ai: config.ai.clone(),
            narratore,
        });
        let modelli = Modelli {
            config: config.clone(),
            timeout,
            attivo: RwLock::new(Arc::clone(&avvio)),
            avvio,
            nomi,
            percorso,
        };
        if !forzato {
            modelli.ripristina();
        }
        Ok(modelli)
    }

    /// Ripristina la scelta salvata; se non è più utilizzabile resta il modello di avvio.
    fn ripristina(&self) {
        let Some(salvato) = fs::read_to_string(&self.percorso)
            .ok()
            .and_then(|t| serde_json::from_str::<FileModello>(&t).ok())
        else {
            return;
        };
        if salvato.profilo == self.avvio.nome {
            return;
        }
        match self.prepara(&salvato.profilo) {
            Ok(m) => self.imposta(m),
            Err(e) => {
                let motivo = match e {
                    ErroreCambio::Sconosciuto => "non è più nell'elenco".to_string(),
                    ErroreCambio::NonUtilizzabile(m) => m,
                };
                registra(&format!(
                    "avviso: il modello salvato «{}» non è utilizzabile ({motivo}); uso «{}»",
                    salvato.profilo, self.avvio.nome
                ));
            }
        }
    }

    /// Modello in uso.
    pub fn attivo(&self) -> Arc<ModelloAttivo> {
        Arc::clone(&self.attivo.read().unwrap_or_else(|e| e.into_inner()))
    }

    fn imposta(&self, modello: Arc<ModelloAttivo>) {
        *self.attivo.write().unwrap_or_else(|e| e.into_inner()) = modello;
    }

    /// Nomi del catalogo, nell'ordine di presentazione.
    pub fn nomi(&self) -> &[String] {
        &self.nomi
    }

    fn risolvi(&self, nome: &str) -> Result<ConfigAi> {
        if nome == self.avvio.nome {
            return Ok(self.avvio.ai.clone());
        }
        let ambiente = |k: &str| {
            if VARIABILI_IGNORATE.contains(&k) {
                None
            } else {
                std::env::var(k).ok()
            }
        };
        let profilo = self
            .config
            .sorgente
            .profili
            .contains_key(nome)
            .then_some(nome);
        self.config.risolvi_ai(profilo, self.timeout, &ambiente)
    }

    /// Elenco per gli amministratori.
    pub fn elenco(&self) -> Vec<VoceModello> {
        let in_uso = self.attivo().nome.clone();
        self.nomi
            .iter()
            .map(|nome| {
                let (descrizione, problema) = match self.risolvi(nome) {
                    Ok(ai) => {
                        let problema = ai.verifica_chiave().err().map(|_| Problema::ChiaveMancante);
                        (descrizione_breve(&ai), problema)
                    }
                    Err(e) => {
                        warn!(profilo = %nome, errore = %format!("{e:#}"), "profilo non valido");
                        (String::new(), Some(Problema::NonValido))
                    }
                };
                VoceModello {
                    nome: nome.clone(),
                    descrizione,
                    problema,
                    attivo: *nome == in_uso,
                }
            })
            .collect()
    }

    fn prepara(&self, nome: &str) -> std::result::Result<Arc<ModelloAttivo>, ErroreCambio> {
        if !self.nomi.iter().any(|n| n == nome) {
            return Err(ErroreCambio::Sconosciuto);
        }
        if nome == self.avvio.nome {
            return Ok(Arc::clone(&self.avvio));
        }
        let non_utilizzabile = |e: anyhow::Error| ErroreCambio::NonUtilizzabile(format!("{e:#}"));
        let ai = self.risolvi(nome).map_err(non_utilizzabile)?;
        ai.verifica_chiave().map_err(non_utilizzabile)?;
        let narratore: Arc<dyn Narratore> =
            Arc::from(ai::crea_narratore(&ai).map_err(non_utilizzabile)?);
        Ok(Arc::new(ModelloAttivo {
            nome: nome.to_string(),
            ai,
            narratore,
        }))
    }

    /// Passa al modello `nome` (senza distinzione tra maiuscole e minuscole se
    /// non c'è ambiguità) e salva la scelta.
    pub fn cambia(&self, nome: &str) -> std::result::Result<Cambio, ErroreCambio> {
        let esatto = self.nomi.iter().find(|n| *n == nome).or_else(|| {
            let mut simili = self.nomi.iter().filter(|n| n.eq_ignore_ascii_case(nome));
            simili.next().filter(|_| simili.next().is_none())
        });
        let nome = esatto.ok_or(ErroreCambio::Sconosciuto)?;
        let modello = self.prepara(nome)?;
        let cambio = Cambio {
            nome: modello.nome.clone(),
            descrizione: descrizione_breve(&modello.ai),
            irraggiungibile: server_irraggiungibile(&modello.ai),
        };
        self.imposta(modello);
        let file = FileModello {
            profilo: cambio.nome.clone(),
        };
        if let Err(e) = scrivi_json_atomico(&self.percorso, &file) {
            warn!(errore = %e, "modello.json non salvato");
        }
        Ok(cambio)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::ai::finto::NarratoreFinto;

    const FILE: &str = r#"
[ai]
fornitore = "finto"
[profili.altro]
fornitore = "finto"
contesto_token = 1234
max_tentativi = 7
[profili.senzachiave]
fornitore = "anthropic"
api_key_env = "VARIABILE_CHE_NON_ESISTE"
[profili.escluso]
fornitore = "finto"
[telegram]
modelli = ["ai", "altro", "senzachiave"]
"#;

    fn config(testo: &str) -> Config {
        let mut c = Config::da_toml(testo).unwrap();
        c.ai = c.risolvi_ai(None, None, &|_| None).unwrap();
        c
    }

    fn modelli(percorso: PathBuf, forzato: bool) -> Modelli {
        Modelli::nuovo(
            &config(FILE),
            Arc::new(NarratoreFinto::new()),
            percorso,
            None,
            forzato,
        )
        .unwrap()
    }

    #[test]
    fn elenco_ristretto_e_cambio_persistente() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("modello.json");
        let m = modelli(p.clone(), false);
        assert_eq!(m.nomi(), ["ai", "altro", "senzachiave"]);
        assert_eq!(m.attivo().nome, "ai");
        let elenco = m.elenco();
        assert!(elenco[0].attivo && elenco[0].problema.is_none());
        assert_eq!(elenco[2].problema, Some(Problema::ChiaveMancante));

        assert_eq!(m.cambia("ALTRO").unwrap().nome, "altro");
        assert_eq!(m.attivo().limiti().contesto_token, 1234);
        assert_eq!(m.attivo().limiti().max_tentativi, 7);
        assert_eq!(m.cambia("escluso"), Err(ErroreCambio::Sconosciuto));
        assert!(matches!(
            m.cambia("senzachiave"),
            Err(ErroreCambio::NonUtilizzabile(_))
        ));
        assert_eq!(m.attivo().nome, "altro", "un errore non cambia modello");

        // La scelta resta dopo il riavvio, salvo profilo forzato.
        assert_eq!(modelli(p.clone(), false).attivo().nome, "altro");
        assert_eq!(modelli(p.clone(), true).attivo().nome, "ai");
        fs::write(&p, r#"{"profilo":"sparito"}"#).unwrap();
        assert_eq!(modelli(p, false).attivo().nome, "ai");
    }

    #[test]
    fn nome_sconosciuto_in_telegram_modelli() {
        let mut c = config(FILE);
        c.telegram.modelli = vec!["boh".into()];
        let dir = tempfile::tempdir().unwrap();
        let e = Modelli::nuovo(
            &c,
            Arc::new(NarratoreFinto::new()),
            dir.path().join("modello.json"),
            None,
            false,
        )
        .err()
        .unwrap();
        assert!(e.to_string().contains("boh"), "{e}");
    }
}
