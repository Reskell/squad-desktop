//! Le petit serveur web local de SQUAD//RETRO :
//! - le téléphone comme manette : une page tactile, ouverte en scannant un
//!   QR code ; chaque téléphone devient une manette Xbox virtuelle (ViGEm)
//!   que tous les émulateurs voient ;
//! - l'overlay OBS : une page à ajouter comme « source navigateur » (le jeu,
//!   le temps, les joueurs de la room), servie au seul PC lui-même.
//!
//! Sécurité : la page manette exige un jeton tiré au hasard à chaque
//! démarrage (dans le QR code) ; sans lui, rien. L'overlay ne répond qu'aux
//! demandes venues du PC lui-même.

use crate::retro::Retro;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Le port d'écoute (un autre est pris si celui-ci est occupé).
pub const PORT: u16 = 47_800;
const PAGE_MANETTE: &str = include_str!("serveur_local/manette.html");
const PAGE_OBS: &str = include_str!("serveur_local/obs.html");

/// L'état d'une manette envoyé par un téléphone (format XInput).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EtatPad {
    pub boutons: u16,
    pub lx: i16,
    pub ly: i16,
    pub gachette_g: u8,
    pub gachette_d: u8,
}

/// Lit « boutons,lx,ly,lt,rt » envoyé par la page.
pub fn lire_etat(texte: &str) -> Option<EtatPad> {
    let v: Vec<&str> = texte.trim().split(',').collect();
    if v.len() != 5 {
        return None;
    }
    Some(EtatPad {
        boutons: v[0].parse().ok()?,
        lx: v[1].parse().ok()?,
        ly: v[2].parse().ok()?,
        gachette_g: v[3].parse().ok()?,
        gachette_d: v[4].parse().ok()?,
    })
}

/// Ce que la fenêtre affiche pour connecter un téléphone.
#[derive(Debug, Clone, serde::Serialize)]
pub struct InfosServeur {
    pub adresse: String,
    pub qr_svg: String,
    pub manettes_virtuelles: bool,
    pub telephones: usize,
}

pub struct ServeurLocal {
    jeton: String,
    port: u16,
    telephones: Arc<Mutex<HashMap<u8, Instant>>>,
}

fn jeton() -> String {
    let a = crate::retro::public::graine();
    let b = a.rotate_left(29) ^ 0x9E37_79B9_7F4A_7C15;
    format!("{a:016x}{b:016x}")
}

fn reponse(texte: impl Into<Vec<u8>>, type_: &str) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    let mut r = tiny_http::Response::from_data(texte.into());
    if let Ok(h) = tiny_http::Header::from_bytes(&b"Content-Type"[..], type_.as_bytes()) {
        r.add_header(h);
    }
    if let Ok(h) = tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]) {
        r.add_header(h);
    }
    r
}

fn parametre<'a>(url: &'a str, nom: &str) -> Option<&'a str> {
    url.split_once('?')?.1.split('&').find_map(|p| p.strip_prefix(nom)?.strip_prefix('='))
}

impl ServeurLocal {
    /// Démarre le serveur (et le fil des manettes virtuelles).
    pub fn demarrer(retro: Arc<Retro>) -> Option<Arc<ServeurLocal>> {
        let serveur = tiny_http::Server::http(("0.0.0.0", PORT)).or_else(|_| tiny_http::Server::http("0.0.0.0:0")).ok()?;
        let port = serveur.server_addr().to_ip().map(|a| a.port()).unwrap_or(PORT);
        let moi = Arc::new(ServeurLocal { jeton: jeton(), port, telephones: Arc::default() });
        let (envoi, reception) = mpsc::channel::<(u8, EtatPad)>();
        std::thread::spawn(move || pads::boucle(reception));
        let m = moi.clone();
        std::thread::spawn(move || {
            for requete in serveur.incoming_requests() {
                m.traiter(requete, &retro, &envoi);
            }
        });
        Some(moi)
    }

    fn traiter(&self, mut requete: tiny_http::Request, retro: &Retro, envoi: &Sender<(u8, EtatPad)>) {
        let url = requete.url().to_string();
        let chemin = url.split('?').next().unwrap_or("");
        let local = requete.remote_addr().is_some_and(|a| a.ip().is_loopback());
        let bon_jeton = parametre(&url, "t") == Some(self.jeton.as_str());
        let r = match (requete.method(), chemin) {
            (tiny_http::Method::Get, "/manette") if bon_jeton => reponse(PAGE_MANETTE, "text/html; charset=utf-8"),
            (tiny_http::Method::Post, "/manette/etat") if bon_jeton => {
                let joueur: u8 = parametre(&url, "j").and_then(|j| j.parse().ok()).filter(|j| (1..=4).contains(j)).unwrap_or(1);
                let mut corps = String::new();
                let _ = std::io::Read::read_to_string(&mut std::io::Read::take(requete.as_reader(), 64), &mut corps);
                match lire_etat(&corps) {
                    Some(e) => {
                        self.telephones.lock().unwrap().insert(joueur, Instant::now());
                        let _ = envoi.send((joueur, e));
                        reponse("ok", "text/plain")
                    }
                    None => reponse("format", "text/plain").with_status_code(400),
                }
            }
            (tiny_http::Method::Get, "/obs") if local => reponse(PAGE_OBS, "text/html; charset=utf-8"),
            (tiny_http::Method::Get, "/obs/etat") if local => reponse(retro.etat_obs().to_string(), "application/json"),
            _ => reponse("SQUAD//RETRO", "text/plain").with_status_code(404),
        };
        let _ = requete.respond(r);
    }

    /// L'adresse à scanner avec le téléphone.
    pub fn adresse_manette(&self) -> String {
        let ip = crate::retro::public::adresse_locale().unwrap_or_else(|| "127.0.0.1".into());
        format!("http://{ip}:{}/manette?t={}", self.port, self.jeton)
    }

    pub fn adresse_obs(&self) -> String {
        format!("http://127.0.0.1:{}/obs", self.port)
    }

    pub fn infos(&self) -> InfosServeur {
        let adresse = self.adresse_manette();
        let qr_svg = qrcode::QrCode::new(adresse.as_bytes())
            .map(|q| q.render::<qrcode::render::svg::Color>().min_dimensions(220, 220).quiet_zone(true).build())
            .unwrap_or_default();
        let telephones = self.telephones.lock().unwrap().values().filter(|t| t.elapsed() < Duration::from_secs(5)).count();
        InfosServeur { adresse, qr_svg, manettes_virtuelles: pads::DISPONIBLE, telephones }
    }
}

/// Les manettes virtuelles. Sous Windows, ViGEmBus (pilote gratuit) crée
/// une vraie manette Xbox par téléphone. Ailleurs, rien (la page répond
/// quand même, pour les tests).
mod pads {
    use super::*;

    #[cfg(windows)]
    pub const DISPONIBLE: bool = true;
    #[cfg(not(windows))]
    pub const DISPONIBLE: bool = false;

    /// Un téléphone silencieux depuis 3 s : sa manette revient au repos
    /// (aucun bouton ne reste enfoncé si le Wi-Fi coupe).
    const SILENCE: Duration = Duration::from_secs(3);

    #[cfg(windows)]
    pub fn boucle(reception: Receiver<(u8, EtatPad)>) {
        use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};
        let Ok(client) = Client::connect() else { return };
        let client = Arc::new(client);
        let mut manettes: HashMap<u8, (Xbox360Wired<Arc<Client>>, Instant)> = HashMap::new();
        loop {
            match reception.recv_timeout(Duration::from_millis(500)) {
                Ok((joueur, e)) => {
                    if !manettes.contains_key(&joueur) {
                        let mut m = Xbox360Wired::new(client.clone(), TargetId::XBOX360_WIRED);
                        if m.plugin().is_err() || m.wait_ready().is_err() {
                            continue;
                        }
                        manettes.insert(joueur, (m, Instant::now()));
                    }
                    if let Some((m, vu)) = manettes.get_mut(&joueur) {
                        *vu = Instant::now();
                        let g = XGamepad {
                            buttons: XButtons { raw: e.boutons },
                            left_trigger: e.gachette_g,
                            right_trigger: e.gachette_d,
                            thumb_lx: e.lx,
                            thumb_ly: e.ly,
                            ..Default::default()
                        };
                        let _ = m.update(&g);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            for (m, vu) in manettes.values_mut() {
                if vu.elapsed() > SILENCE {
                    let _ = m.update(&XGamepad::default());
                }
            }
            // Un téléphone parti depuis une minute : sa manette est débranchée.
            manettes.retain(|_, (m, vu)| {
                let garder = vu.elapsed() < Duration::from_secs(60);
                if !garder {
                    let _ = m.unplug();
                }
                garder
            });
        }
    }

    #[cfg(not(windows))]
    pub fn boucle(reception: Receiver<(u8, EtatPad)>) {
        while !matches!(reception.recv_timeout(SILENCE), Err(RecvTimeoutError::Disconnected)) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn etats_et_parametres() {
        assert_eq!(lire_etat("4096,-32768,32767,0,255"), Some(EtatPad { boutons: 4096, lx: -32768, ly: 32767, gachette_g: 0, gachette_d: 255 }));
        assert_eq!(lire_etat("1,2"), None);
        assert_eq!(lire_etat("70000,0,0,0,0"), None);
        assert_eq!(parametre("/manette?t=abc&j=2", "j"), Some("2"));
        assert_eq!(parametre("/manette", "t"), None);
    }

    fn demande(port: u16, texte: &str) -> String {
        let mut f = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        f.write_all(texte.as_bytes()).unwrap();
        let mut r = String::new();
        let _ = f.read_to_string(&mut r);
        r
    }

    #[test]
    fn jeton_obligatoire() {
        let d = tempfile::tempdir().unwrap();
        let retro = Arc::new(Retro::charger(Some(d.path().to_path_buf())));
        let s = ServeurLocal::demarrer(retro).unwrap();
        let sans = demande(s.port, "GET /manette HTTP/1.0\r\n\r\n");
        assert!(sans.starts_with("HTTP/1.0 404") || sans.starts_with("HTTP/1.1 404"), "{sans}");
        let avec = demande(s.port, &format!("GET /manette?t={} HTTP/1.0\r\n\r\n", s.jeton));
        assert!(avec.contains("200") && avec.contains("SQUAD"), "{avec}");
        let etat = demande(s.port, &format!("POST /manette/etat?t={}&j=2 HTTP/1.0\r\nContent-Length: 12\r\n\r\n4096,0,0,0,0", s.jeton));
        assert!(etat.contains("ok"));
        assert_eq!(s.infos().telephones, 1);
        assert!(s.infos().qr_svg.starts_with("<?xml") || s.infos().qr_svg.contains("<svg"));
        let obs = demande(s.port, "GET /obs/etat HTTP/1.0\r\n\r\n");
        assert!(obs.contains("\"partie\""), "{obs}");
    }
}
