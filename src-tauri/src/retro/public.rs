//! SQUAD//RETRO pour tout le monde (la version publique et gratuite) :
//! rangement automatique, import depuis d'autres émulateurs, vérification
//! des dumps, relais sans ports, invitation vérifiée, carnet de progression,
//! sauvegarde voyageuse, réglages partagés, clips, coop à distance (Wii U,
//! DS), profil invité, batteries des manettes.
//!
//! Les états qui ne vivent que le temps d'une session (tunnel du relais,
//! enregistreur de clips, Sunshine) sont gardés ici, à part de `Retro`.

use super::*;
use squad_retro::import::{RegionCarte, Source, Trouvaille};
use squad_retro::{capture, carnet, communaute, diffusion, dump, import, rangement, relais, voyage};
use std::process::Command;

static TUNNELS: Mutex<Vec<relais::Tunnel>> = Mutex::new(Vec::new());
static PASSERELLE: Mutex<Option<relais::Passerelle>> = Mutex::new(None);
static TAMPON: Mutex<Option<Child>> = Mutex::new(None);
static SUNSHINE: Mutex<Option<Child>> = Mutex::new(None);
static BATTERIES: Mutex<Vec<Batterie>> = Mutex::new(Vec::new());
static DERNIERE_ROOM: Mutex<Option<Room>> = Mutex::new(None);

/// Les composants qu'on n'installe que si la personne s'en sert.
pub const OPTIONNELS: [&str; 3] = ["ffmpeg", "sunshine", "moonlight"];

/// Un dossier de jeux en plus du dossier principal (import d'EmuDeck…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DossierEnPlus {
    pub console: Console,
    pub chemin: String,
}

/// Les réglages de la version publique, modifiables depuis la fenêtre.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReglagesPublic {
    pub relais: Option<String>,
    pub voyage: bool,
    pub clips: bool,
    pub langue: Option<String>,
    pub mode_tv: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Rangement {
    pub chemin: String,
    pub console: Option<Console>,
    pub possibles: Vec<Console>,
    pub range: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct VerifDump {
    pub console: Option<Console>,
    pub verification: dump::Verification,
}

#[derive(Debug, Clone, Serialize)]
pub struct BilanImport {
    pub dossiers: usize,
    pub sauvegardes: usize,
}

/// Ce que l'invité sait avant de cliquer.
#[derive(Debug, Clone, Serialize)]
pub struct VerifInvitation {
    pub invitation: Invitation,
    /// Le fichier identique à celui de l'hôte, s'il est dans la bibliothèque.
    pub mon_fichier: Option<String>,
    /// Les versions du même jeu présentes mais différentes.
    pub autres_versions: Vec<String>,
    /// Les émulateurs à installer ou mettre à jour avant de rejoindre.
    pub a_installer: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Batterie {
    pub manette: String,
    /// None : sur secteur ou inconnu.
    pub pourcent: Option<u8>,
    pub en_charge: bool,
}

/// Les batteries, notées par le fil des manettes.
pub fn noter_batteries(g: &gilrs::Gilrs) {
    let l = g
        .gamepads()
        .map(|(_, p)| {
            let (pourcent, en_charge) = match p.power_info() {
                gilrs::PowerInfo::Discharging(n) => (Some(n), false),
                gilrs::PowerInfo::Charging(n) => (Some(n), true),
                gilrs::PowerInfo::Charged => (Some(100), true),
                _ => (None, false),
            };
            Batterie { manette: p.name().to_string(), pourcent, en_charge }
        })
        .collect();
    *BATTERIES.lock().unwrap() = l;
}

pub fn batteries() -> Vec<Batterie> {
    BATTERIES.lock().unwrap().clone()
}

/// La room vue en dernier (pour l'overlay OBS).
pub fn noter_room(room: &Room) {
    *DERNIERE_ROOM.lock().unwrap() = Some(room.clone());
}

/// Ferme le relais et la passerelle d'une room quittée.
pub fn fermer_relais() {
    TUNNELS.lock().unwrap().clear();
    *PASSERELLE.lock().unwrap() = None;
    *DERNIERE_ROOM.lock().unwrap() = None;
}

/// Le dossier personnel (pour chercher les anciens émulateurs).
fn maison() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// Une graine qui change à chaque appel (code d'appairage, jeton…).
pub fn graine() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7)
        ^ (std::process::id() as u64) << 32
}

impl Retro {
    /// Le dossier partagé de la bande : celui de la synchronisation, sinon
    /// un dossier local (le carnet marche alors pour soi seul).
    pub fn partage(&self) -> PathBuf {
        match self.reglages().dossier_synchro {
            Some(d) if Path::new(&d).is_dir() => PathBuf::from(d).join("SQUAD-RETRO"),
            _ => self.donnees.join("partage"),
        }
    }

    pub fn reglages_public(&self, p: ReglagesPublic) -> Result<(), String> {
        let relais = p.relais.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
        if let Some(r) = &relais {
            if r.len() > 120 || r.contains(char::is_whitespace) || r.contains('/') {
                return Err("L'adresse du relais ressemble à « relais.exemple.fr » ou « 1.2.3.4:47700 ».".into());
            }
        }
        let langue = p.langue.filter(|l| l == "fr" || l == "en");
        self.modifier(|r| {
            r.relais = relais;
            r.voyage = p.voyage;
            r.clips = p.clips;
            r.langue = langue;
            r.mode_tv = p.mode_tv;
        });
        Ok(())
    }

    /// Autorise l'installation d'un composant optionnel (Sunshine, ffmpeg…).
    pub fn activer_optionnel(&self, nom: &str) -> Result<(), String> {
        if !OPTIONNELS.contains(&nom) {
            return Err("Composant inconnu.".into());
        }
        self.modifier(|r| {
            if !r.optionnels.iter().any(|n| n == nom) {
                r.optionnels.push(nom.to_string());
            }
        });
        Ok(())
    }

    /// Faut-il installer ce composant ? Les optionnels seulement si demandés.
    pub fn a_installer(&self, nom: &str) -> bool {
        !OPTIONNELS.contains(&nom) || self.reglages().optionnels.iter().any(|n| n == nom)
    }

    // ----- Rangement et dumps -----

    fn racine_jeux(&self) -> Result<PathBuf, String> {
        let d = self.reglages().dossier_jeux.ok_or("Choisis d'abord le dossier de tes jeux.")?;
        Ok(PathBuf::from(d))
    }

    /// Range des fichiers (ou le contenu de dossiers) glissés dans l'appli.
    pub fn ranger(&self, chemins: Vec<String>) -> Result<Vec<Rangement>, String> {
        let racine = self.racine_jeux()?;
        let mut l = Vec::new();
        for c in chemins {
            let p = PathBuf::from(&c);
            let trouves = if p.is_dir() { rangement::explorer(&p) } else { vec![rangement::reconnaitre(&p)] };
            if trouves.is_empty() {
                l.push(Rangement { chemin: c, console: None, possibles: vec![], range: None, message: "Aucun jeu reconnu.".into() });
            }
            for r in trouves {
                let chemin = r.chemin.to_string_lossy().into_owned();
                match r.console {
                    Some(console) => match rangement::ranger(&r.chemin, console, &racine) {
                        Ok(n) => l.push(Rangement { chemin, console: Some(console), possibles: vec![], range: Some(n.to_string_lossy().into_owned()), message: format!("Rangé dans {}.", console.nom()) }),
                        Err(e) => l.push(Rangement { chemin, console: Some(console), possibles: vec![], range: None, message: e }),
                    },
                    None if !r.possibles.is_empty() => l.push(Rangement { chemin, console: None, possibles: r.possibles, range: None, message: "Quelle console ?".into() }),
                    None => l.push(Rangement { chemin, console: None, possibles: vec![], range: None, message: "Ce n'est pas un jeu reconnu.".into() }),
                }
            }
        }
        Ok(l)
    }

    /// Range un fichier dont la console a été choisie à la main.
    pub fn ranger_comme(&self, chemin: &str, console: Console) -> Result<String, String> {
        let p = PathBuf::from(chemin);
        if !console.accepte(&p) {
            return Err(format!("La {} ne lit pas ce format.", console.nom()));
        }
        rangement::ranger(&p, console, &self.racine_jeux()?).map(|n| n.to_string_lossy().into_owned())
    }

    pub fn verifier_dump(&self, chemin: &str, console: Option<Console>) -> VerifDump {
        let p = PathBuf::from(chemin);
        let console = console.or_else(|| rangement::reconnaitre(&p).console);
        let verification = match console {
            Some(c) => dump::verifier(&p, c),
            None => dump::Verification { statut: dump::Statut::Incertain, details: vec!["Console non reconnue : choisis-la pour vérifier.".into()] },
        };
        VerifDump { console, verification }
    }

    // ----- Import depuis d'autres émulateurs et depuis ses consoles -----

    pub fn chercher_imports(&self) -> Vec<Trouvaille> {
        maison().map(|m| import::chercher(&m, &self.emplacements())).unwrap_or_default()
    }

    /// Cherche dans un dossier choisi à la main.
    pub fn chercher_import_dans(&self, dossier: &str) -> Result<Trouvaille, String> {
        let d = Path::new(dossier);
        let ou = self.emplacements();
        import::retroarch(&d.join("retroarch.cfg"), &ou)
            .or_else(|| import::dolphin(d, &ou))
            .or_else(|| import::dolphin(&d.join("User"), &ou))
            .or_else(|| import::emudeck(d, &ou))
            .ok_or_else(|| "Rien trouvé ici : choisis le dossier de RetroArch, le dossier User de Dolphin ou le dossier Emulation d'EmuDeck.".into())
    }

    /// Importe : les dossiers de jeux s'ajoutent à la bibliothèque (rien
    /// n'est déplacé), les sauvegardes sont recopiées.
    pub fn importer(&self, source: Source, racine: &str) -> Result<BilanImport, String> {
        let ou = self.emplacements();
        let d = Path::new(racine);
        let t = match source {
            Source::Retroarch => import::retroarch(&d.join("retroarch.cfg"), &ou),
            Source::Dolphin => import::dolphin(d, &ou),
            Source::Emudeck => import::emudeck(d, &ou),
        }
        .ok_or("Ce dossier n'est plus lisible.")?;
        let sauvegardes = import::importer_sauvegardes(&t)?;
        let mut ajoutes = 0;
        self.modifier(|r| {
            for dj in &t.dossiers {
                let e = DossierEnPlus { console: dj.console, chemin: dj.chemin.to_string_lossy().into_owned() };
                if !r.dossiers_en_plus.contains(&e) {
                    r.dossiers_en_plus.push(e);
                    ajoutes += 1;
                }
            }
        });
        Ok(BilanImport { dossiers: ajoutes, sauvegardes })
    }

    pub fn retirer_dossier(&self, chemin: &str) {
        self.modifier(|r| r.dossiers_en_plus.retain(|d| d.chemin != chemin));
    }

    pub fn importer_sauvegarde_console(&self, chemin: &str, region: RegionCarte) -> Result<String, String> {
        import::sauvegarde_console(Path::new(chemin), region, &self.emplacements())
    }

    // ----- Invitation vérifiée et relais -----

    /// L'empreinte d'une version de jeu, comme la room la calcule.
    pub(super) fn empreinte(v: &squad_retro::Variante) -> Result<String, String> {
        match &v.empreintes {
            Some(e) => Ok(e.sha1.clone()),
            None => Ok(installation::sha256(&fs::read(&v.chemin).map_err(|e| e.to_string())?)),
        }
    }

    /// Avant même de cliquer : a-t-on le bon fichier, les bons émulateurs ?
    pub fn verifier_invitation(&self, lien: &str) -> Result<VerifInvitation, String> {
        let invitation = Invitation::lire_partout(lien)?;
        let simple = bibliotheque::simplifier(&invitation.titre);
        let candidats: Vec<squad_retro::Variante> = self
            .derniere
            .lock()
            .unwrap()
            .fiches
            .iter()
            .filter(|f| f.console == invitation.console && bibliotheque::simplifier(&f.titre) == simple)
            .flat_map(|f| f.variantes.clone())
            .collect();
        let mut mon_fichier = None;
        let mut autres_versions = Vec::new();
        for v in &candidats {
            let chemin = v.chemin.to_string_lossy().into_owned();
            match (&invitation.sha1, Self::empreinte(v)) {
                (Some(h), Ok(mien)) if *h == mien => mon_fichier = Some(chemin),
                (None, _) if mon_fichier.is_none() => mon_fichier = Some(chemin),
                _ => autres_versions.push(chemin),
            }
        }
        let installe = Etat::charger(&self.emplacements()).versions();
        let a_installer = netplay::composants_requis(invitation.console).into_iter().filter(|c| !installe.contains_key(c)).collect();
        Ok(VerifInvitation { invitation, mon_fichier, autres_versions, a_installer })
    }

    /// Ouvre les tunnels du relais pour une room hébergée ici.
    pub(super) fn ouvrir_relais(&self, id: &str, port_jeu: Option<u16>) -> Result<Option<String>, String> {
        let Some(r) = self.reglages().relais else { return Ok(None) };
        let mut t = vec![relais::Tunnel::ouvrir(&r, id, room_reseau::PORT_ROOM)?];
        if let Some(p) = port_jeu {
            t.push(relais::Tunnel::ouvrir(&r, &relais::code_jeu(id), p)?);
        }
        *TUNNELS.lock().unwrap() = t;
        Ok(Some(r))
    }

    /// Côté invité : la partie RetroArch passe aussi par le relais.
    pub(super) fn passerelle_jeu(&self, relais_adr: &str, room: &str) -> Result<u16, String> {
        let p = relais::Passerelle::ouvrir(relais_adr, &relais::code_jeu(room))?;
        let port = p.port;
        *PASSERELLE.lock().unwrap() = Some(p);
        Ok(port)
    }

    // ----- Carnet de progression -----

    pub fn carnet(&self, titre: &str) -> Vec<carnet::Note> {
        carnet::lire(&self.partage(), titre)
    }

    pub fn ecrire_carnet(&self, titre: &str, texte: &str) -> Result<Vec<carnet::Note>, String> {
        let note = carnet::Note { quand_ms: room_reseau::maintenant_ms(), auteur: self.pseudo(), texte: texte.into() };
        carnet::ecrire(&self.partage(), titre, &note)?;
        Ok(self.carnet(titre))
    }

    // ----- Sauvegarde voyageuse -----

    /// Synchronise la sauvegarde d'un jeu avec le dossier partagé, si
    /// l'option est cochée. Appelé avant le lancement et après la partie.
    pub(super) fn voyager(&self, console: Console, titre: &str, rom: &Path) -> Option<Result<squad_retro::synchro::Bilan, String>> {
        let r = self.reglages();
        if !r.voyage || r.dossier_synchro.is_none() {
            return None;
        }
        let id = jaquettes::id_disque(rom);
        let elements = voyage::elements(console, rom, &self.emplacements(), id.as_deref());
        if elements.is_empty() {
            return None;
        }
        Some(voyage::synchroniser(titre, &elements, &self.partage()))
    }

    // ----- Réglages et manettes de la communauté -----

    pub async fn reglages_communaute(&self, console: Console, titre: &str) -> Result<communaute::ReglagesPartages, String> {
        let t = telecharger_texte(&communaute::url_reglages(console, titre))
            .await
            .map_err(|_| "Personne n'a encore partagé de réglages pour ce jeu.".to_string())?;
        communaute::lire_reglages(&t)
    }

    pub fn proposer_reglages(&self, console: Console, titre: &str, note: &str) -> Result<String, String> {
        let fiche = self.fiches_perso.lock().unwrap().get(&cle_jeu(console, titre)).cloned().unwrap_or_default();
        if fiche.reglages == ReglagesJeu::default() {
            return Err("Règle d'abord ce jeu (onglet Réglages de sa fiche), puis partage.".into());
        }
        Ok(communaute::proposer_reglages(
            console,
            &communaute::ReglagesPartages { titre: titre.into(), auteur: self.pseudo(), note: note.chars().take(200).collect(), reglages: fiche.reglages },
        ))
    }

    fn manette_branchee(&self) -> Result<String, String> {
        self.manettes.lock().unwrap().first().cloned().ok_or_else(|| "Branche d'abord ta manette.".into())
    }

    pub async fn manette_communaute(&self, console: Console) -> Result<String, String> {
        let nom = self.manette_branchee()?;
        let t = telecharger_texte(&communaute::url_manette(&nom, console))
            .await
            .map_err(|_| format!("Personne n'a encore partagé de profil pour « {nom} » sur cette console."))?;
        let m = communaute::lire_manette(&t)?;
        let mut profil = self.profil(console);
        profil.mapping = Some(m.mapping);
        self.enregistrer_profil(profil)?;
        Ok(format!("Profil de {} appliqué (partagé par {}).", m.manette, m.auteur))
    }

    pub fn proposer_manette(&self, console: Console) -> Result<String, String> {
        let nom = self.manette_branchee()?;
        let mapping = self.profil(console).mapping.ok_or("Configure d'abord ta manette avec l'assistant.")?;
        Ok(communaute::proposer_manette(&communaute::ManettePartagee { manette: nom, console, auteur: self.pseudo(), mapping }))
    }

    // ----- Clips -----

    fn dossier_tampon(&self) -> PathBuf {
        self.donnees.join("tampon-clips")
    }

    /// Démarre l'enregistrement tournant pendant une partie (si activé).
    pub(super) fn demarrer_tampon(&self) {
        let ou = self.emplacements();
        if !self.reglages().clips || !ou.ffmpeg().is_file() {
            return;
        }
        let d = self.dossier_tampon();
        let _ = fs::remove_dir_all(&d);
        if fs::create_dir_all(&d).is_err() {
            return;
        }
        let mut c = Command::new(ou.ffmpeg());
        c.args(capture::arguments_tampon(&d)).stdin(std::process::Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000); // pas de fenêtre de console
        }
        if let Ok(enfant) = c.spawn() {
            *TAMPON.lock().unwrap() = Some(enfant);
        }
    }

    pub(super) fn arreter_tampon(&self) {
        if let Some(mut e) = TAMPON.lock().unwrap().take() {
            // « q » demande à ffmpeg de finir proprement le morceau en cours.
            if let Some(mut entree) = e.stdin.take() {
                use std::io::Write;
                let _ = entree.write_all(b"q");
            }
            std::thread::sleep(Duration::from_millis(800));
            let _ = e.kill();
            let _ = e.wait();
        }
    }

    /// Fabrique le clip des 30 dernières secondes. Retourne son chemin.
    pub fn clip(&self) -> Result<String, String> {
        let ou = self.emplacements();
        if TAMPON.lock().unwrap().is_none() {
            return Err("Les clips ne tournent pas : active-les dans Réglages > Clips, puis lance un jeu.".into());
        }
        fs::create_dir_all(ou.clips()).map_err(|e| e.to_string())?;
        let titre = self.en_cours().map(|(_, t, _)| t).unwrap_or_else(|| "clip".into());
        let propre: String = titre.chars().map(|c| if c.is_alphanumeric() || c == ' ' { c } else { '-' }).collect();
        let sortie = ou.clips().join(format!("{} {}.mp4", propre.trim(), room_reseau::maintenant_ms() / 1000));
        let args = capture::arguments_clip(&self.dossier_tampon(), &sortie, 30)?;
        let mut c = Command::new(ou.ffmpeg());
        c.args(args);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let s = c.status().map_err(|e| format!("ffmpeg ne démarre pas : {e}"))?;
        if !s.success() || !sortie.is_file() {
            return Err("Le clip n'a pas pu être assemblé.".into());
        }
        Ok(sortie.to_string_lossy().into_owned())
    }

    pub fn dossier_clips(&self) -> PathBuf {
        self.emplacements().clips()
    }

    // ----- Coop à distance (Sunshine / Moonlight) -----

    fn identifiants_sunshine(&self) -> (String, String) {
        let f = self.donnees.join("sunshine-identifiants.txt");
        if let Some((u, p)) = fs::read_to_string(&f).ok().and_then(|t| t.trim().split_once(':').map(|(a, b)| (a.to_string(), b.to_string()))) {
            return (u, p);
        }
        let mdp = format!("{:016x}", graine());
        let _ = fs::write(&f, format!("squad:{mdp}"));
        ("squad".into(), mdp)
    }

    /// L'hôte démarre la diffusion. Retourne son adresse sur le réseau local.
    pub fn diffusion_hote(&self) -> Result<String, String> {
        let exe = diffusion::sunshine(&self.emplacements());
        if !exe.is_file() {
            return Err("Sunshine n'est pas installé : clique sur « Installer » dans Coop à distance.".into());
        }
        let mut deja = SUNSHINE.lock().unwrap();
        if deja.as_mut().is_none_or(|e| e.try_wait().ok().flatten().is_some()) {
            let (u, p) = self.identifiants_sunshine();
            let dossier = exe.parent().unwrap_or(Path::new("."));
            let _ = Command::new(&exe).current_dir(dossier).args(diffusion::arguments_identifiants(&u, &p)).status();
            *deja = Some(Command::new(&exe).current_dir(dossier).spawn().map_err(|e| format!("Sunshine ne démarre pas : {e}"))?);
        }
        Ok(adresse_locale().unwrap_or_else(|| "ton adresse IP".into()))
    }

    pub fn arreter_diffusion(&self) {
        if let Some(mut e) = SUNSHINE.lock().unwrap().take() {
            let _ = e.kill();
            let _ = e.wait();
        }
    }

    /// L'hôte accepte un pote avec le code à 4 chiffres affiché chez lui.
    pub async fn diffusion_accepter(&self, code: String, nom: String) -> Result<(), String> {
        if code.len() != 4 || !code.bytes().all(|o| o.is_ascii_digit()) {
            return Err("Le code fait 4 chiffres.".into());
        }
        let (u, p) = self.identifiants_sunshine();
        let _ = rustls::crypto::ring::default_provider().install_default();
        // Sunshine répond en local avec un certificat qu'il a signé lui-même.
        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())?;
        let r = client
            .post(format!("https://localhost:{}/api/pin", diffusion::PORT_WEB_SUNSHINE))
            .basic_auth(u, Some(p))
            .header("Content-Type", "application/json")
            .body(diffusion::corps_code(&code, &nom))
            .send()
            .await
            .map_err(|_| "Sunshine ne répond pas : lance d'abord la diffusion.".to_string())?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err("Sunshine a refusé ce code : vérifie-le avec ton pote.".into())
        }
    }

    /// L'invité s'appaire : Moonlight attend que l'hôte entre le code.
    pub fn diffusion_appairer(&self, hote: &str) -> Result<String, String> {
        let exe = diffusion::moonlight(&self.emplacements());
        if !exe.is_file() {
            return Err("Moonlight n'est pas installé : clique sur « Installer » dans Coop à distance.".into());
        }
        let hote = hote_valide(hote)?;
        let code = diffusion::code_appairage(graine());
        Command::new(&exe).args(diffusion::arguments_appairage(&hote, &code)).spawn().map_err(|e| e.to_string())?;
        Ok(code)
    }

    pub fn diffusion_recevoir(&self, hote: &str) -> Result<(), String> {
        let exe = diffusion::moonlight(&self.emplacements());
        let hote = hote_valide(hote)?;
        Command::new(&exe).args(diffusion::arguments_reception(&hote)).spawn().map(|_| ()).map_err(|e| format!("Moonlight ne démarre pas : {e}"))
    }

    /// Le dossier des jeux d'une console (créé s'il manque), ou le dossier
    /// des jeux tout entier.
    pub fn dossier_jeux_de(&self, console: Option<Console>) -> Result<PathBuf, String> {
        let racine = self.racine_jeux()?;
        let d = match console {
            Some(c) => racine.join(c.dossier()),
            None => racine,
        };
        fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(d)
    }

    // ----- Switch (Nextendo) -----

    /// Copie les clés de sa Switch (prod.keys) dans Nextendo.
    pub fn cles_switch(&self, prod: &Path) -> Result<(), String> {
        squad_retro::autonomes::installer_cles_switch(&self.emplacements(), prod)
    }

    /// Où en est la Switch : installé, clés, firmware.
    pub fn etat_switch(&self) -> serde_json::Value {
        let ou = self.emplacements();
        serde_json::json!({
            "installe": squad_retro::autonomes::exe_nextendo(&ou).is_file(),
            "cles": squad_retro::autonomes::cles_switch(&ou).is_file(),
            "firmware": squad_retro::autonomes::firmware_switch(&ou),
        })
    }

    /// Ouvre Nextendo sans jeu : installer le firmware, se connecter au
    /// réseau Nextendo, régler la manette.
    pub fn ouvrir_nextendo(&self) -> Result<(), String> {
        let ou = self.emplacements();
        let exe = squad_retro::autonomes::exe_nextendo(&ou);
        if !exe.is_file() {
            return Err("Nextendo n'est pas installé : clique sur « Installer / mettre à jour ».".into());
        }
        squad_retro::autonomes::preparer_nextendo(&ou).map_err(|e| e.to_string())?;
        Command::new(&exe).current_dir(exe.parent().unwrap_or(Path::new("."))).spawn().map(|_| ()).map_err(|e| format!("Nextendo ne démarre pas : {e}"))
    }

    // ----- Profil invité -----

    /// Un profil temporaire pour un pote de passage : il s'efface en partant.
    pub fn entrer_invite(&self) -> Result<Compte, String> {
        self.sortir_invite();
        let c = self.enregistrer_compte(Compte { id: String::new(), pseudo: "Invité".into(), avatar: Avatar::depuis("Invité") })?;
        let id = c.id.clone();
        self.modifier(|r| r.invite = Some(id));
        Ok(c)
    }

    /// Efface le profil invité (au départ, ou au démarrage s'il traîne).
    pub fn sortir_invite(&self) {
        let Some(id) = self.reglages().invite else { return };
        let actif = self.comptes.lock().unwrap().actif.clone();
        if actif.as_deref() == Some(id.as_str()) {
            let _ = self.choisir_compte(None);
        }
        self.supprimer_compte(&id);
        let _ = fs::remove_dir_all(self.donnees.join("profils").join(&id));
        self.modifier(|r| r.invite = None);
    }

    // ----- Overlay OBS -----

    /// Ce que l'overlay OBS affiche.
    pub fn etat_obs(&self) -> serde_json::Value {
        let partie = self.en_cours().map(|(c, t, debut)| serde_json::json!({ "console": c.nom(), "titre": t, "debut_ms": debut }));
        let room = DERNIERE_ROOM.lock().unwrap().clone().map(|r| {
            serde_json::json!({
                "titre": r.titre,
                "joueurs": r.places.iter().map(|p| serde_json::json!({ "pseudo": p.pseudo, "port": p.port, "spectateur": p.spectateur })).collect::<Vec<_>>(),
            })
        });
        serde_json::json!({ "pseudo": self.pseudo(), "partie": partie, "room": room, "maintenant_ms": room_reseau::maintenant_ms() })
    }
}

/// Une adresse d'hôte raisonnable (nom, IPv4 ou IPv6), sans option cachée.
fn hote_valide(hote: &str) -> Result<String, String> {
    let h = hote.trim();
    if h.is_empty() || h.len() > 100 || h.starts_with('-') || !h.chars().all(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(c)) {
        return Err("Adresse de l'hôte invalide (ex. 192.168.1.20 ou pc-de-flo).".into());
    }
    Ok(h.to_string())
}

/// L'adresse de ce PC sur le réseau local.
pub fn adresse_locale() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotes_et_optionnels() {
        assert!(hote_valide("192.168.1.20").is_ok());
        assert!(hote_valide("--help").is_err());
        assert!(hote_valide("a b").is_err());
        let d = tempfile::tempdir().unwrap();
        let r = Retro::charger(Some(d.path().to_path_buf()));
        assert!(r.a_installer("retroarch"));
        assert!(!r.a_installer("sunshine"));
        r.activer_optionnel("sunshine").unwrap();
        assert!(r.a_installer("sunshine"));
        assert!(r.activer_optionnel("virus").is_err());
        assert!(r.reglages_public(ReglagesPublic { relais: Some("relais.exemple.fr".into()), ..Default::default() }).is_ok());
        assert!(r.reglages_public(ReglagesPublic { relais: Some("http://x/y".into()), ..Default::default() }).is_err());
    }

    #[test]
    fn invite_temporaire() {
        let d = tempfile::tempdir().unwrap();
        let r = Retro::charger(Some(d.path().to_path_buf()));
        let c = r.entrer_invite().unwrap();
        assert_eq!(r.comptes.lock().unwrap().actif.as_deref(), Some(c.id.as_str()));
        r.sortir_invite();
        assert!(r.comptes.lock().unwrap().liste.is_empty());
        assert!(r.reglages().invite.is_none());
    }

    #[test]
    fn rangement_et_carnet() {
        let d = tempfile::tempdir().unwrap();
        let r = Retro::charger(Some(d.path().to_path_buf()));
        assert!(r.ranger(vec!["x".into()]).is_err(), "pas de dossier de jeux");
        r.choisir_dossier_jeux(&d.path().join("jeux"));
        let depot = d.path().join("depot");
        fs::create_dir_all(&depot).unwrap();
        fs::write(depot.join("Jeu.gba"), vec![0u8; 0x200]).unwrap();
        let l = r.ranger(vec![depot.to_string_lossy().into_owned()]).unwrap();
        assert_eq!(l.len(), 1);
        assert!(l[0].range.is_some(), "{:?}", l[0]);
        assert!(d.path().join("jeux/gba/Jeu.gba").is_file());
        let notes = r.ecrire_carnet("Zelda", "Temple du vent").unwrap();
        assert_eq!(notes.len(), 1);
    }
}
