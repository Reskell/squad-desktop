//! SQUAD//RETRO dans l'app : les jeux rétro de la personne, lancés en un clic.
//!
//! Le moteur (dépôt Squad-retro) fait le travail : reconnaître les jeux,
//! écrire les configs, préparer les commandes, installer les émulateurs,
//! tenir la room. Ici, l'app garde l'état de la personne, télécharge, lance
//! les processus et prévient la fenêtre (événements « retro-… »).
//!
//! Sécurité : la fenêtre ne peut lancer que des fichiers trouvés par le
//! dernier scan, et l'app ne télécharge que les adresses des manifestes
//! publiés dans le dépôt Squad-retro, vérifiées par empreinte.
//!
//! Tout vit dans `<données de l'app>/retro/` et `retro.json`.

use serde::{Deserialize, Serialize};
use squad_retro::avatar::{self, Avatar, Compte, Comptes, Croise};
use squad_retro::bibliotheque::{self, Bibliotheque, Options};
use squad_retro::jaquettes;
use squad_retro::profil::ReglagesJeu;
use squad_retro::triches::{self, Code};
use squad_retro::catalogue::{Catalogue, Statut};
use squad_retro::historique::{Historique, Partie};
use squad_retro::installation::{self, Etat};
use squad_retro::manettes::{self, BoutonPad, Etape};
use squad_retro::mods::{self, CatalogueMods, Installes};
use squad_retro::netplay::{self, Invitation, Place, Role, Room, Session};
use squad_retro::region::ORDRE_PAR_DEFAUT;
use squad_retro::room_reseau::{self, ClientRoom, Nouvelle, ServeurRoom};
use squad_retro::versions::{Action, Canal, Validees};
use squad_retro::{diagnostic, lancement, sauvegarde, Console, Emplacements, Fiche, Profil, Region};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

pub mod public;

/// Ce que la personne a choisi.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReglagesRetro {
    /// Le dossier qui contient `nes/`, `snes/`… (et `dats/` pour les bases).
    pub dossier_jeux: Option<String>,
    /// Un RetroArch déjà installé (sinon celui installé par SQUAD).
    pub retroarch: Option<String>,
    /// Le pseudo affiché en netplay.
    #[serde(default)]
    pub pseudo: Option<String>,
    #[serde(default)]
    pub canal: Canal,
    /// La révision des versions validées déjà appliquée.
    #[serde(default)]
    pub revision: u32,
    /// La palette de l'interface (« squad », « gamecube »…).
    #[serde(default)]
    pub theme: Option<String>,
    /// Vrai pour le thème clair.
    #[serde(default)]
    pub clair: bool,
    /// Vrai pour couper les sons de menu.
    #[serde(default)]
    pub muet: bool,
    /// Vrai pour entrer directement avec le dernier profil, sans l'écran de choix.
    #[serde(default)]
    pub entrer_direct: bool,
    /// Le dossier où les sauvegardes sont synchronisées (NAS, Google Drive…).
    #[serde(default)]
    pub dossier_synchro: Option<String>,
    /// Le compte RetroAchievements (jeton seulement, jamais le mot de passe).
    #[serde(default)]
    pub retroachievements: Option<squad_retro::succes::CompteRa>,
    /// Les pseudos RetroAchievements de la bande, pour le classement.
    #[serde(default)]
    pub ra_bande: Vec<String>,
    /// Vrai si une clé d'API web est enregistrée (la clé elle-même reste dans
    /// son propre fichier et ne part jamais vers la fenêtre).
    #[serde(default)]
    pub ra_cle: bool,
    /// Des dossiers de jeux en plus (importés d'EmuDeck, de RetroArch…).
    #[serde(default)]
    pub dossiers_en_plus: Vec<public::DossierEnPlus>,
    /// Option « partage de sauvegarde » : la sauvegarde d'un jeu passe d'un
    /// hôte à l'autre par le dossier partagé.
    #[serde(default)]
    pub voyage: bool,
    /// Le clip des 30 dernières secondes (enregistrement tournant en partie).
    #[serde(default)]
    pub clips: bool,
    /// Le relais pour héberger sans ouvrir de ports (« relais.exemple.fr »).
    #[serde(default)]
    pub relais: Option<String>,
    /// « fr » ou « en » (None : la langue du système).
    #[serde(default)]
    pub langue: Option<String>,
    /// Mode TV : plein écran, interface agrandie, tout à la manette.
    #[serde(default)]
    pub mode_tv: bool,
    /// L'id du profil invité en cours (effacé en partant).
    #[serde(default)]
    pub invite: Option<String>,
    /// Les composants optionnels demandés (Sunshine, Moonlight, ffmpeg).
    #[serde(default)]
    pub optionnels: Vec<String>,
}

#[derive(Serialize, Clone)]
pub struct VarianteVisible {
    pub chemin: String,
    pub nom: String,
    pub region: Region,
    pub reconnu: bool,
    /// Vrai si c'est une variante installée par un mod.
    pub mod_installe: bool,
}

#[derive(Serialize, Clone)]
pub struct FicheVisible {
    pub console: Console,
    pub console_nom: &'static str,
    pub titre: String,
    pub statut: Statut,
    pub statut_texte: &'static str,
    pub notes: String,
    pub joueurs: u8,
    pub netplay: bool,
    /// Temps joué, en secondes.
    pub temps: u64,
    /// L'adresse de la jaquette (base publique, rien n'est livré avec l'app).
    pub jaquette: String,
    pub variantes: Vec<VarianteVisible>,
    /// Ce que le profil actif a noté sur ce jeu.
    pub perso: MaFiche,
}

/// Ce qu'un profil note sur un jeu : statut, favori, étiquettes, collections,
/// notes, réglages propres au jeu, codes de triche et options des mods.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaFiche {
    /// « a_faire », « en_cours », « fini », « cent » (100 %), ou rien.
    pub statut: Option<String>,
    pub favori: bool,
    pub etiquettes: Vec<String>,
    pub collections: Vec<String>,
    pub note: String,
    /// Le salon Discord de la bande pour ce jeu, ouvert au lancement.
    pub discord: String,
    pub reglages: ReglagesJeu,
    pub codes: Vec<Code>,
    /// Pour chaque mod : option → choix.
    pub options_mods: BTreeMap<String, BTreeMap<String, usize>>,
}

impl MaFiche {
    fn nettoyer(mut self) -> MaFiche {
        const STATUTS: [&str; 4] = ["a_faire", "en_cours", "fini", "cent"];
        self.statut = self.statut.filter(|s| STATUTS.contains(&s.as_str()));
        let propre = |v: Vec<String>| -> Vec<String> {
            let mut l: Vec<String> = v
                .iter()
                .map(|e| e.trim().chars().filter(|c| !c.is_control()).take(30).collect::<String>())
                .filter(|e| !e.is_empty())
                .collect();
            l.sort();
            l.dedup();
            l.truncate(20);
            l
        };
        self.etiquettes = propre(self.etiquettes);
        self.collections = propre(self.collections);
        self.note = self.note.chars().take(4000).collect();
        let d = self.discord.trim();
        self.discord = if d.starts_with("https://discord.com/") || d.starts_with("https://discord.gg/") || d.starts_with("discord://") { d.chars().take(300).collect() } else { String::new() };
        self.codes.truncate(100);
        self
    }
    fn vide(&self) -> bool {
        *self == MaFiche::default()
    }
}

/// Une partie rétro terminée, en attente d'envoi au site SQUAD//LOG.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PartieRetro {
    pub id: String,
    pub console: Console,
    pub titre: String,
    pub started_at: u64,
    pub ended_at: u64,
}

/// La room ouverte sur ce PC, telle que le site l'annonce à la bande.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RoomPublique {
    pub console: Console,
    pub titre: String,
    pub lien: String,
    pub joueurs: usize,
    pub places: usize,
    pub privee: bool,
}

/// Un pote de la bande vu par le site : ce qu'il fait, et sa room s'il en a une.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PoteEnLigne {
    pub pseudo: String,
    /// Le jeu en cours (n'importe lequel, rétro ou non).
    pub titre: Option<String>,
    pub room_titre: Option<String>,
    pub room_lien: Option<String>,
    pub room_joueurs: Option<usize>,
    pub room_places: Option<usize>,
}

/// La Wii U (Cemu) et la DS (melonDS) n'ont pas de jeu en ligne par la room.
fn sans_jeu_en_ligne(console: Console) -> Result<(), String> {
    match console.moteur() {
        squad_retro::Moteur::Cemu => Err("Cemu n'a pas de jeu en ligne entre potes : la Wii U se joue seul ou à plusieurs sur ce PC.".into()),
        squad_retro::Moteur::Nextendo => Err("La Switch joue en ligne dans le jeu lui-même : mode en ligne par ton compte Nextendo, ou « Jeu local / sans fil local » entre joueurs Nextendo.".into()),
        squad_retro::Moteur::MelonDs => Err("Pour la DS, le multijoueur passe par melonDS : menu Multijoueur > « Héberger une partie LAN » (même réseau ou Tailscale).".into()),
        _ => Ok(()),
    }
}

/// Le bilan du profil actif.
#[derive(Serialize, Clone, Default)]
pub struct Stats {
    pub total_s: u64,
    pub sessions: usize,
    pub jours: usize,
    pub plus_longue_s: u64,
    pub par_console: Vec<(Console, u64)>,
    pub top: Vec<(Console, String, u64)>,
    pub finis: usize,
    pub cent: usize,
    pub favoris: usize,
}

#[derive(Serialize, Clone)]
pub struct ConsoleVisible {
    pub console: Console,
    pub nom: &'static str,
    /// Ce qui manque, en clair (vide = prête).
    pub manques: Vec<String>,
    /// Vrai si l'installation automatique peut tout régler.
    pub installable: bool,
    pub configuree: bool,
}

#[derive(Serialize, Clone)]
pub struct EtatVisible {
    pub reglages: ReglagesRetro,
    pub consoles: Vec<ConsoleVisible>,
    pub versions: BTreeMap<String, String>,
    pub dossier_bios: String,
    pub manettes: Vec<String>,
    pub comptes: Comptes,
}

#[derive(Serialize, Clone)]
pub struct ProgresInstallation {
    pub composant: String,
    pub etape: String,
    pub fait: usize,
    pub total: usize,
}

pub struct Retro {
    reglages: Mutex<ReglagesRetro>,
    fichier: Option<PathBuf>,
    donnees: PathBuf,
    derniere: Mutex<Bibliotheque>,
    profils: Mutex<BTreeMap<Console, Profil>>,
    historique: Mutex<Historique>,
    catalogue: Mutex<Catalogue>,
    catalogue_mods: Mutex<CatalogueMods>,
    mods_installes: Mutex<Installes>,
    erreurs: Mutex<Vec<String>>,
    partie_test: Mutex<Option<Child>>,
    manettes: Mutex<Vec<String>>,
    serveur: Mutex<Option<Arc<ServeurRoom>>>,
    client: Mutex<Option<Arc<ClientRoom>>>,
    /// La partie prévue par la room : lancée à la fin du compte à rebours.
    prevue: Mutex<Option<(String, Session)>>,
    /// Vrai pendant une installation : une seule à la fois.
    installation: std::sync::atomic::AtomicBool,
    comptes: Mutex<Comptes>,
    croises: Mutex<Vec<Croise>>,
    /// Les fiches du profil actif, par « console/titre ».
    fiches_perso: Mutex<BTreeMap<String, MaFiche>>,
    /// Le jeu rétro qui tourne : (console, titre, début en ms).
    en_cours: Mutex<Option<(Console, String, u64)>>,
    /// Le lien et le dernier état de la room ouverte ici (hôte).
    room_ouverte: Mutex<Option<(String, Room)>>,
    /// Les potes de la bande en ligne, d'après le site.
    squad: Mutex<Vec<PoteEnLigne>>,
}

fn cle_jeu(console: Console, titre: &str) -> String {
    format!("{}/{}", console.dossier(), titre.to_lowercase())
}

fn lire_json<T: for<'a> Deserialize<'a> + Default>(f: &Path) -> T {
    fs::read_to_string(f).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn ecrire_json<T: Serialize>(f: &Path, v: &T) {
    if let Some(d) = f.parent() {
        let _ = fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(v) {
        let _ = fs::write(f, t);
    }
}

impl Retro {
    pub fn charger(donnees_app: Option<PathBuf>) -> Self {
        let r = Self::charger_sans_profil(donnees_app);
        // Un profil invité oublié (appli fermée brutalement) ne survit pas.
        r.sortir_invite();
        r.charger_profil();
        r
    }

    /// Le dossier des données propres au profil actif (historique, fiches).
    fn fichier_profil(&self, nom: &str) -> PathBuf {
        match &self.comptes.lock().unwrap().actif {
            Some(id) => self.donnees.join("profils").join(id).join(nom),
            None => self.donnees.join(nom),
        }
    }

    /// Recharge l'historique et les fiches du profil actif. Un nouveau profil
    /// part de l'historique commun d'avant les profils.
    fn charger_profil(&self) {
        let f = self.fichier_profil("historique.json");
        let f = if f.is_file() { f } else { self.donnees.join("historique.json") };
        *self.historique.lock().unwrap() = Historique::charger(&f);
        *self.fiches_perso.lock().unwrap() = lire_json(&self.fichier_profil("fiches.json"));
    }

    fn charger_sans_profil(donnees_app: Option<PathBuf>) -> Self {
        let fichier = donnees_app.as_ref().map(|d| d.join("retro.json"));
        let reglages = fichier.as_deref().map(lire_json).unwrap_or_default();
        let donnees = donnees_app.unwrap_or_else(|| PathBuf::from(".")).join("retro");
        let profils: BTreeMap<Console, Profil> = lire_json(&donnees.join("profils.json"));
        let comptes: Comptes = lire_json(&donnees.join("comptes.json"));
        let croises: Vec<Croise> = lire_json(&donnees.join("croises.json"));
        let catalogue = fs::read_to_string(donnees.join("catalogue.json"))
            .ok()
            .and_then(|t| Catalogue::lire(&t).ok())
            .unwrap_or_default();
        Retro {
            reglages: Mutex::new(reglages),
            fichier,
            historique: Mutex::new(Historique::default()),
            catalogue_mods: Mutex::new(lire_json(&donnees.join("mods-catalogue.json"))),
            mods_installes: Mutex::new(Installes::charger(&donnees.join("variantes").join("mods.json"))),
            catalogue: Mutex::new(catalogue),
            profils: Mutex::new(profils),
            donnees,
            derniere: Mutex::new(Bibliotheque::default()),
            erreurs: Mutex::new(Vec::new()),
            partie_test: Mutex::new(None),
            manettes: Mutex::new(Vec::new()),
            serveur: Mutex::new(None),
            client: Mutex::new(None),
            prevue: Mutex::new(None),
            installation: Default::default(),
            comptes: Mutex::new(comptes),
            croises: Mutex::new(croises),
            fiches_perso: Mutex::new(BTreeMap::new()),
            en_cours: Mutex::new(None),
            room_ouverte: Mutex::new(None),
            squad: Mutex::new(Vec::new()),
        }
    }

    pub fn reglages(&self) -> ReglagesRetro {
        self.reglages.lock().unwrap().clone()
    }

    fn modifier(&self, f: impl FnOnce(&mut ReglagesRetro)) {
        f(&mut self.reglages.lock().unwrap());
        if let Some(fichier) = &self.fichier {
            ecrire_json(fichier, &self.reglages());
        }
    }

    pub fn choisir_dossier_jeux(&self, dossier: &Path) {
        self.modifier(|r| r.dossier_jeux = Some(dossier.to_string_lossy().into_owned()));
    }
    pub fn choisir_retroarch(&self, exe: Option<&Path>) {
        self.modifier(|r| r.retroarch = exe.map(|e| e.to_string_lossy().into_owned()));
    }
    pub fn choisir_pseudo(&self, pseudo: &str) {
        let p: String = pseudo.trim().chars().filter(|c| !c.is_control()).take(24).collect();
        self.modifier(|r| r.pseudo = (!p.is_empty()).then_some(p));
    }
    pub fn choisir_canal(&self, canal: Canal) {
        self.modifier(|r| {
            r.canal = canal;
            r.revision = 0;
        });
    }

    pub fn emplacements(&self) -> Emplacements {
        match self.reglages().retroarch {
            Some(exe) => Emplacements::avec_retroarch(Path::new(&exe), &self.donnees),
            None => Emplacements::geres(&self.donnees),
        }
    }

    pub fn noter_erreur(&self, e: &str) {
        let mut erreurs = self.erreurs.lock().unwrap();
        erreurs.push(e.to_string());
        let trop = erreurs.len().saturating_sub(50);
        erreurs.drain(..trop);
    }

    fn pseudo(&self) -> String {
        self.reglages().pseudo.unwrap_or_else(|| "Joueur".into())
    }

    pub fn profil(&self, console: Console) -> Profil {
        self.profils.lock().unwrap().get(&console).cloned().unwrap_or_else(|| Profil::par_defaut(console))
    }

    pub fn enregistrer_profil(&self, profil: Profil) -> Result<(), String> {
        if let Some(m) = &profil.mapping {
            let conflits = m.conflits();
            if !conflits.is_empty() {
                return Err(format!("Un même bouton sert deux fois ({conflits:?}) : corrige le mapping."));
            }
        }
        let mut profils = self.profils.lock().unwrap();
        profils.insert(profil.console, profil);
        ecrire_json(&self.donnees.join("profils.json"), &*profils);
        Ok(())
    }

    pub fn etat(&self) -> EtatVisible {
        let ou = self.emplacements();
        let profils = self.profils.lock().unwrap().clone();
        EtatVisible {
            reglages: self.reglages(),
            consoles: Console::TOUTES
                .into_iter()
                .map(|c| {
                    let m = lancement::manques(c, &ou);
                    ConsoleVisible {
                        console: c,
                        nom: c.nom(),
                        installable: m.iter().all(|x| x.installable()),
                        manques: m.iter().map(|x| x.message(c)).collect(),
                        configuree: profils.get(&c).map(|p| p.configure).unwrap_or(false),
                    }
                })
                .collect(),
            versions: Etat::charger(&ou).versions(),
            dossier_bios: ou.bios().to_string_lossy().into_owned(),
            manettes: self.manettes.lock().unwrap().clone(),
            comptes: self.comptes.lock().unwrap().clone(),
        }
    }

    // ----- Profils SQUAD, avatars, plaza, thème -----

    fn ecrire_comptes(&self) {
        ecrire_json(&self.donnees.join("comptes.json"), &*self.comptes.lock().unwrap());
    }

    /// Crée ou modifie un profil ; le nouveau profil devient le profil actif.
    pub fn enregistrer_compte(&self, compte: Compte) -> Result<Compte, String> {
        let nouveau = compte.id.is_empty();
        let c = self.comptes.lock().unwrap().enregistrer(compte, || {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
            format!("p{t:x}")
        })?;
        self.ecrire_comptes();
        let actif = self.comptes.lock().unwrap().actif.clone();
        if nouveau || actif.as_deref() == Some(c.id.as_str()) {
            self.choisir_compte(Some(&c.id))?;
        }
        Ok(c)
    }

    pub fn supprimer_compte(&self, id: &str) {
        self.comptes.lock().unwrap().supprimer(id);
        self.ecrire_comptes();
    }

    /// Entre avec un profil : son pseudo devient le pseudo en ligne.
    pub fn choisir_compte(&self, id: Option<&str>) -> Result<(), String> {
        let pseudo = {
            let mut c = self.comptes.lock().unwrap();
            match id {
                Some(id) => {
                    let p = c.liste.iter().find(|x| x.id == id).map(|x| x.pseudo.clone()).ok_or("Profil introuvable.")?;
                    c.actif = Some(id.to_string());
                    Some(p)
                }
                None => {
                    c.actif = None;
                    None
                }
            }
        };
        self.ecrire_comptes();
        if let Some(p) = pseudo {
            self.modifier(|r| r.pseudo = Some(p));
        }
        self.charger_profil();
        Ok(())
    }

    fn avatar(&self) -> Avatar {
        self.comptes.lock().unwrap().actif().map(|c| c.avatar).unwrap_or_else(|| Avatar::depuis(&self.pseudo()))
    }

    pub fn choisir_theme(&self, theme: Option<String>, clair: bool, muet: bool, entrer_direct: bool) {
        let theme = theme.filter(|t| t.len() <= 24 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        self.modifier(|r| {
            r.theme = theme;
            r.clair = clair;
            r.muet = muet;
            r.entrer_direct = entrer_direct;
        });
    }

    /// Les joueurs croisés en room, le plus récent d'abord.
    pub fn croises(&self) -> Vec<Croise> {
        self.croises.lock().unwrap().clone()
    }

    fn noter_croises(&self, room: &Room) {
        let moi = self.pseudo();
        let vu = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
        let mut liste = self.croises.lock().unwrap();
        let avant = liste.clone();
        for p in room.places.iter().filter(|p| !p.pseudo.eq_ignore_ascii_case(&moi)) {
            avatar::noter_croise(
                &mut liste,
                Croise { pseudo: p.pseudo.clone(), avatar: p.avatar.unwrap_or_else(|| Avatar::depuis(&p.pseudo)), jeu: room.titre.clone(), vu },
            );
        }
        if *liste != avant {
            ecrire_json(&self.donnees.join("croises.json"), &*liste);
        }
    }

    /// Scanne le dossier des jeux et les variantes installées par des mods.
    pub fn scanner(&self) -> Result<Vec<FicheVisible>, String> {
        let reglages = self.reglages();
        let en_plus = reglages.dossiers_en_plus.clone();
        let racine = match reglages.dossier_jeux {
            Some(d) => PathBuf::from(d),
            None if !en_plus.is_empty() => self.donnees.join("jeux"),
            None => return Err("Choisis d'abord le dossier de tes jeux.".to_string()),
        };
        if !racine.is_dir() && en_plus.is_empty() {
            return Err(format!("Le dossier {} est introuvable.", racine.display()));
        }
        let bases = bibliotheque::charger_bases(&racine.join("dats"));
        let options = Options { bases: &bases, ordre: &ORDRE_PAR_DEFAUT };
        let mut biblio = Bibliotheque::scanner(&racine, &options);
        let mut ajouts = Bibliotheque::scanner(&self.donnees.join("variantes"), &options).fiches;
        for d in &en_plus {
            ajouts.extend(bibliotheque::scanner_console(d.console, Path::new(&d.chemin), &options));
        }
        for f in ajouts {
            match biblio.fiches.iter_mut().find(|x| x.console == f.console && x.titre.eq_ignore_ascii_case(&f.titre)) {
                Some(x) => x.variantes.extend(f.variantes),
                None => biblio.fiches.push(f),
            }
        }
        biblio.fiches.sort_by_key(|a| (a.console, a.titre.to_lowercase()));
        *self.derniere.lock().unwrap() = biblio;
        Ok(self.visibles(|_| true))
    }

    fn visibles(&self, filtre: impl Fn(&Fiche) -> bool) -> Vec<FicheVisible> {
        let biblio = self.derniere.lock().unwrap();
        biblio.fiches.iter().filter(|f| filtre(f)).map(|f| self.visible(f)).collect()
    }

    fn visible(&self, fiche: &Fiche) -> FicheVisible {
        let catalogue = self.catalogue.lock().unwrap();
        let info = catalogue.info(fiche.console, &fiche.titre);
        let variantes_mods = self.donnees.join("variantes");
        FicheVisible {
            console: fiche.console,
            console_nom: fiche.console.nom(),
            titre: fiche.titre.clone(),
            statut: info.map(|i| i.statut).unwrap_or_default(),
            statut_texte: info.map(|i| i.statut).unwrap_or_default().texte(),
            notes: info.map(|i| i.notes.clone()).unwrap_or_default(),
            joueurs: info.map(|i| i.joueurs).unwrap_or(1),
            netplay: info.map(|i| i.netplay).unwrap_or(false),
            temps: self.historique.lock().unwrap().temps(fiche.console, &fiche.titre),
            jaquette: {
                let v = fiche.preferee();
                let nom = if v.reconnu {
                    v.nom.clone()
                } else {
                    v.chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| v.nom.clone())
                };
                jaquettes::jaquette(fiche.console, &v.chemin, &nom)
            },
            perso: self.fiches_perso.lock().unwrap().get(&cle_jeu(fiche.console, &fiche.titre)).cloned().unwrap_or_default(),
            variantes: fiche
                .variantes
                .iter()
                .map(|v| VarianteVisible {
                    chemin: v.chemin.to_string_lossy().into_owned(),
                    nom: v.nom.clone(),
                    region: v.region,
                    reconnu: v.reconnu,
                    mod_installe: v.chemin.starts_with(&variantes_mods),
                })
                .collect(),
        }
    }

    pub fn rechercher(&self, texte: &str) -> Vec<FicheVisible> {
        let biblio = self.derniere.lock().unwrap().clone();
        biblio.rechercher(texte).into_iter().map(|f| self.visible(f)).collect()
    }

    /// Un jeu au hasard, avec au moins `joueurs` joueurs (1 = tous les jeux).
    pub fn au_hasard(&self, joueurs: u8, console: Option<Console>) -> Option<FicheVisible> {
        let biblio = self.derniere.lock().unwrap().clone();
        let catalogue = self.catalogue.lock().unwrap().clone();
        let graine = room_reseau::maintenant_ms();
        biblio
            .au_hasard(
                |f| {
                    console.map(|c| c == f.console).unwrap_or(true)
                        && catalogue.info(f.console, &f.titre).map(|i| i.joueurs).unwrap_or(1) >= joueurs
                },
                graine,
            )
            .map(|f| self.visible(f))
    }

    pub fn reprendre(&self) -> Vec<Partie> {
        self.historique.lock().unwrap().reprendre(5).into_iter().cloned().collect()
    }

    pub fn doublons(&self) -> Vec<Vec<String>> {
        self.derniere
            .lock()
            .unwrap()
            .doublons()
            .into_iter()
            .map(|g| g.into_iter().map(|p| p.to_string_lossy().into_owned()).collect())
            .collect()
    }

    /// Retrouve un fichier du dernier scan (le seul moyen de lancer quelque chose).
    fn trouver(&self, chemin: &str) -> Result<(Console, String, squad_retro::Variante), String> {
        let biblio = self.derniere.lock().unwrap();
        biblio
            .fiches
            .iter()
            .flat_map(|f| f.variantes.iter().map(move |v| (f, v)))
            .find(|(_, v)| v.chemin.to_string_lossy() == chemin)
            .map(|(f, v)| (f.console, f.titre.clone(), v.clone()))
            .ok_or_else(|| "Ce jeu n'est plus dans la bibliothèque : relance le scan.".to_string())
    }

    /// Lance un jeu (en solo ou en netplay). Retourne le processus lancé.
    pub fn lancer(self: &Arc<Self>, chemin: &str, session: Option<Session>, app: Option<AppHandle>) -> Result<(), String> {
        let resultat = self.lancer_sans_noter(chemin, session, app);
        if let Err(e) = &resultat {
            self.noter_erreur(e);
        }
        resultat
    }

    fn lancer_sans_noter(self: &Arc<Self>, chemin: &str, session: Option<Session>, app: Option<AppHandle>) -> Result<(), String> {
        let (console, titre, variante) = self.trouver(chemin)?;
        let ou = self.emplacements();
        lancement::verifier(console, &ou)?;
        let options = self
            .catalogue
            .lock()
            .unwrap()
            .info(console, &titre)
            .map(|i| i.options.clone())
            .unwrap_or_default();
        let perso = self.fiches_perso.lock().unwrap().get(&cle_jeu(console, &titre)).cloned().unwrap_or_default();
        let profil = self.profil(console).avec_options(&options).avec_reglages(&perso.reglages);
        // Sauvegarde voyageuse : on récupère la plus récente de la bande.
        if let Some(Err(e)) = self.voyager(console, &titre, &variante.chemin) {
            self.noter_erreur(&format!("Sauvegarde partagée non récupérée : {e}"));
        }
        lancement::preparer(console, &ou, &profil, session.as_ref())
            .map_err(|e| format!("Impossible d'écrire la config de {} : {e}", console.nom()))?;
        self.ecrire_codes(console, &variante.chemin, &perso)
            .map_err(|e| format!("Impossible d'écrire les codes de {titre} : {e}"))?;
        self.ecrire_retroachievements(console)
            .map_err(|e| format!("Impossible d'écrire la config RetroAchievements : {e}"))?;
        let commande = lancement::commande(console, &variante.chemin, &ou, session.as_ref());
        let mut enfant = commande
            .vers_process()
            .spawn()
            .map_err(|e| format!("Impossible de lancer {} : {e}", commande.programme.display()))?;

        let debut = room_reseau::maintenant_ms();
        self.historique.lock().unwrap().commencer(Partie {
            console,
            titre: titre.clone(),
            chemin: variante.chemin.clone(),
            debut_ms: debut,
            duree_s: 0,
        });
        self.ecrire_historique();
        *self.en_cours.lock().unwrap() = Some((console, titre.clone(), debut));
        self.demarrer_tampon();
        if let Some(app) = &app {
            let _ = app.emit("retro-partie", serde_json::json!({ "titre": titre, "en_cours": true }));
            // Le site annonce « en jeu » à la bande.
            let _ = app.emit("en-cours", ());
        }
        // Un fil attend la fin de la partie pour noter le temps joué.
        let moi = self.clone();
        let chemin_partie = variante.chemin.clone();
        std::thread::spawn(move || {
            let _ = enfant.wait();
            let fin = room_reseau::maintenant_ms();
            moi.historique.lock().unwrap().terminer(&chemin_partie, fin);
            moi.ecrire_historique();
            *moi.en_cours.lock().unwrap() = None;
            moi.arreter_tampon();
            if let Some(Err(e)) = moi.voyager(console, &titre, &chemin_partie) {
                moi.noter_erreur(&format!("Sauvegarde partagée non déposée : {e}"));
            }
            if moi.reglages().dossier_synchro.is_some() {
                let _ = moi.synchroniser();
            }
            moi.noter_a_envoyer(PartieRetro { id: format!("retro-{debut}"), console, titre: titre.clone(), started_at: debut, ended_at: fin });
            if let Some(app) = app {
                let _ = app.emit("retro-partie", serde_json::json!({ "titre": titre, "en_cours": false }));
                let _ = app.emit("en-cours", ());
                let _ = app.emit("parties", ());
            }
        });
        Ok(())
    }

    /// Écrit les codes actifs (les miens + les options du mod) là où
    /// l'émulateur les lit. Sans code actif, le fichier est vidé.
    fn ecrire_codes(&self, console: Console, fichier: &Path, perso: &MaFiche) -> std::io::Result<()> {
        let mut codes: Vec<Code> = perso.codes.clone();
        if let Some(id) = self.mods_installes.lock().unwrap().mod_du_fichier(fichier).map(str::to_string) {
            if let Some(m) = self.catalogue_mods.lock().unwrap().mods.iter().find(|m| m.id == id) {
                let choix = perso.options_mods.get(&id).cloned().unwrap_or_default();
                codes.extend(triches::codes_des_options(&m.options, &choix));
            }
        }
        let ou = self.emplacements();
        if matches!(console, Console::WiiU | Console::Nds | Console::Switch) {
            // Cemu, melonDS et Nextendo gèrent leurs codes eux-mêmes.
            return Ok(());
        }
        if matches!(console, Console::Gamecube | Console::Wii) {
            let Some(id) = jaquettes::id_disque(fichier) else { return Ok(()) };
            let dossier = ou.dossier_dolphin().join("GameSettings");
            fs::create_dir_all(&dossier)?;
            let actifs = codes.iter().any(|c| c.actif);
            let ini = dossier.join(format!("{id}.ini"));
            if actifs {
                fs::write(&ini, triches::ini_dolphin(&codes))?;
                // Les codes ne sont lus que si les triches sont permises.
                let dolphin = ou.dossier_dolphin().join("Config").join("Dolphin.ini");
                let mut t = fs::read_to_string(&dolphin).unwrap_or_default();
                if !t.contains("EnableCheats") {
                    t = t.replacen("[Core]\n", "[Core]\nEnableCheats = True\n", 1);
                    fs::write(&dolphin, t)?;
                }
            } else if ini.is_file() {
                fs::write(&ini, "")?;
            }
        } else {
            let core = triches::nom_core_retroarch(console);
            let dossier = ou.configs().join("cheats").join(core);
            fs::create_dir_all(&dossier)?;
            let nom = fichier.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            fs::write(dossier.join(format!("{nom}.cht")), triches::cht_retroarch(&codes))?;
            let cfg = squad_retro::retroarch::chemin_config(&ou.configs(), console);
            let mut t = fs::read_to_string(&cfg).unwrap_or_default();
            t.push_str(&format!(
                "cheat_database_path = \"{}\"\napply_cheats_after_load = \"true\"\n",
                ou.configs().join("cheats").to_string_lossy().replace('\\', "/")
            ));
            fs::write(&cfg, t)?;
        }
        Ok(())
    }

    // ----- RetroAchievements -----

    fn ecrire_retroachievements(&self, console: Console) -> std::io::Result<()> {
        let Some(compte) = self.reglages().retroachievements else { return Ok(()) };
        let ou = self.emplacements();
        match console.moteur() {
            squad_retro::Moteur::Retroarch { .. } => {
                let cfg = squad_retro::retroarch::chemin_config(&ou.configs(), console);
                let mut t = fs::read_to_string(&cfg).unwrap_or_default();
                for l in squad_retro::succes::lignes_retroarch(&compte) {
                    t.push_str(&l);
                    t.push('\n');
                }
                fs::write(cfg, t)
            }
            squad_retro::Moteur::Dolphin => {
                let dossier = ou.dossier_dolphin().join("Config");
                fs::create_dir_all(&dossier)?;
                fs::write(dossier.join("RetroAchievements.ini"), squad_retro::succes::ini_dolphin(&compte))
            }
            _ => Ok(()),
        }
    }

    /// Se connecter à RetroAchievements : on ne garde que le jeton.
    pub async fn connexion_ra(&self, utilisateur: String, mot_de_passe: String, hardcore: bool) -> Result<String, String> {
        let corps = squad_retro::succes::corps_connexion(utilisateur.trim(), &mot_de_passe);
        let reponse = reqwest::Client::new()
            .post(squad_retro::succes::URL_CONNEXION)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("User-Agent", "SQUAD-RETRO/1.0")
            .body(corps)
            .send()
            .await
            .map_err(|_| "RetroAchievements ne répond pas. Vérifie ta connexion.".to_string())?
            .text()
            .await
            .map_err(|_| "Réponse illisible de RetroAchievements.".to_string())?;
        let mut compte = squad_retro::succes::lire_reponse(&reponse)?;
        compte.hardcore = hardcore;
        let nom = compte.utilisateur.clone();
        self.modifier(|r| r.retroachievements = Some(compte));
        Ok(nom)
    }

    pub fn reglage_ra(&self, hardcore: Option<bool>, deconnecter: bool) {
        self.modifier(|r| {
            if deconnecter {
                r.retroachievements = None;
            } else if let (Some(c), Some(h)) = (r.retroachievements.as_mut(), hardcore) {
                c.hardcore = h;
            }
        });
    }

    /// La clé d'API web RetroAchievements, dans son propre fichier sur ce PC.
    fn fichier_cle_ra(&self) -> PathBuf {
        self.donnees.join("ra-cle.txt")
    }

    /// Enregistre (ou efface) la clé et la liste des pseudos de la bande.
    pub fn reglages_classement_ra(&self, cle: Option<String>, bande: Vec<String>) -> Result<(), String> {
        if let Some(c) = cle {
            let c: String = c.trim().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            if c.is_empty() {
                let _ = fs::remove_file(self.fichier_cle_ra());
            } else {
                fs::write(self.fichier_cle_ra(), &c).map_err(|e| e.to_string())?;
            }
        }
        let mut bande: Vec<String> = bande
            .iter()
            .map(|b| b.trim().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(30).collect::<String>())
            .filter(|b| !b.is_empty())
            .collect();
        bande.dedup();
        bande.truncate(20);
        let cle = self.fichier_cle_ra().is_file();
        self.modifier(|r| {
            r.ra_bande = bande;
            r.ra_cle = cle;
        });
        Ok(())
    }

    /// Le classement de la bande : soi-même plus les pseudos listés.
    pub async fn classement_ra(&self) -> Result<Vec<squad_retro::succes::Joueur>, String> {
        use squad_retro::succes;
        let cle = fs::read_to_string(self.fichier_cle_ra()).map_err(|_| "Ajoute d'abord ta clé d'API web RetroAchievements.".to_string())?;
        let r = self.reglages();
        let mut noms: Vec<String> = r.retroachievements.iter().map(|c| c.utilisateur.clone()).collect();
        for b in r.ra_bande {
            if !noms.iter().any(|n| n.eq_ignore_ascii_case(&b)) {
                noms.push(b);
            }
        }
        if noms.is_empty() {
            return Err("Connecte ton compte ou ajoute les pseudos de la bande.".into());
        }
        let client = reqwest::Client::new();
        let lire = |url: String| {
            let client = client.clone();
            async move {
                client.get(url).header("User-Agent", "SQUAD-RETRO/1.0").send().await.ok()?.text().await.ok()
            }
        };
        let mut joueurs = Vec::new();
        for n in noms {
            let Some(points) = lire(succes::url_points(&n, cle.trim())).await else {
                return Err("RetroAchievements ne répond pas. Vérifie ta connexion.".into());
            };
            let Ok((points, points_soft)) = succes::lire_points(&points) else { continue };
            let recents = lire(succes::url_recents(&n, cle.trim(), 7)).await.map(|t| succes::lire_recents(&t)).unwrap_or_default();
            joueurs.push(succes::Joueur { utilisateur: n, points, points_soft, recents });
        }
        Ok(succes::classer(joueurs))
    }

    // ----- Sauvegardes synchronisées (NAS, cloud) -----

    /// Les dossiers de sauvegardes de chaque émulateur, avec leur nom dans le
    /// dossier synchronisé.
    fn dossiers_de_sauvegardes(&self) -> Vec<(&'static str, PathBuf)> {
        let ou = self.emplacements();
        vec![
            ("retroarch", ou.sauvegardes()),
            ("dolphin-gc", ou.dossier_dolphin().join("GC")),
            ("dolphin-wii", ou.dossier_dolphin().join("Wii").join("title")),
            ("cemu", squad_retro::autonomes::dossier_cemu(&ou).join("mlc01").join("usr").join("save")),
        ]
    }

    pub fn choisir_synchro(&self, dossier: Option<&Path>) {
        self.modifier(|r| r.dossier_synchro = dossier.map(|d| d.to_string_lossy().into_owned()));
    }

    /// Synchronise toutes les sauvegardes avec le dossier choisi.
    pub fn synchroniser(&self) -> Result<squad_retro::synchro::Bilan, String> {
        let Some(distant) = self.reglages().dossier_synchro.map(PathBuf::from) else {
            return Err("Choisis d'abord un dossier de synchronisation (NAS, Google Drive…).".into());
        };
        if !distant.is_dir() {
            return Err(format!("Le dossier {} est introuvable (NAS éteint ou disque débranché ?).", distant.display()));
        }
        let racine = distant.join("SQUAD-RETRO");
        let mut total = squad_retro::synchro::Bilan::default();
        for (nom, local) in self.dossiers_de_sauvegardes() {
            let b = squad_retro::synchro::synchroniser(&local, &racine.join(nom))
                .map_err(|e| format!("Synchronisation de {nom} impossible : {e}"))?;
            total.envoyes += b.envoyes;
            total.recus += b.recus;
        }
        Ok(total)
    }

    // ----- Lien avec le site SQUAD//LOG -----

    /// Garde une partie finie (au moins une minute) pour le site.
    fn noter_a_envoyer(&self, p: PartieRetro) {
        if p.ended_at.saturating_sub(p.started_at) < 60_000 {
            return;
        }
        let f = self.donnees.join("a-envoyer.json");
        let mut liste: Vec<PartieRetro> = lire_json(&f);
        liste.push(p);
        let trop = liste.len().saturating_sub(500);
        liste.drain(..trop);
        ecrire_json(&f, &liste);
    }

    /// Les parties rétro que le site doit enregistrer.
    pub fn parties_a_envoyer(&self) -> Vec<PartieRetro> {
        lire_json(&self.donnees.join("a-envoyer.json"))
    }

    /// Le site a enregistré ces parties : on les oublie.
    pub fn parties_envoyees(&self, ids: &[String]) {
        let f = self.donnees.join("a-envoyer.json");
        let mut liste: Vec<PartieRetro> = lire_json(&f);
        liste.retain(|p| !ids.contains(&p.id));
        ecrire_json(&f, &liste);
    }

    /// Le jeu rétro en cours, pour l'annonce « en jeu » du site.
    pub fn en_cours(&self) -> Option<(Console, String, u64)> {
        self.en_cours.lock().unwrap().clone()
    }

    /// La room ouverte ici, si on est l'hôte et qu'elle attend des joueurs.
    pub fn room_publique(&self) -> Option<RoomPublique> {
        let (lien, room) = self.room_ouverte.lock().unwrap().clone()?;
        Some(RoomPublique { console: room.console, titre: room.titre, lien, joueurs: room.places.len(), places: room.max, privee: room.privee })
    }

    /// Ce que le site sait de la bande : qui est en ligne, à quoi il joue,
    /// et les rooms ouvertes. Le compte SQUAD devient aussi un profil ici
    /// (créé au besoin, et actif si aucun profil ne l'est).
    pub fn noter_squad(&self, moi: Option<String>, potes: Vec<PoteEnLigne>) {
        let potes: Vec<PoteEnLigne> = potes
            .into_iter()
            .filter(|p| p.room_lien.as_deref().map(|l| l.starts_with(netplay::SCHEMA)).unwrap_or(true))
            .take(50)
            .collect();
        *self.squad.lock().unwrap() = potes;
        let Some(pseudo) = moi.map(|p| Compte::pseudo_propre(&p)).filter(|p| !p.is_empty()) else { return };
        let existe = self.comptes.lock().unwrap().liste.iter().find(|c| c.pseudo.eq_ignore_ascii_case(&pseudo)).map(|c| c.id.clone());
        let id = match existe {
            Some(id) => id,
            None => match self.enregistrer_compte(Compte { id: String::new(), pseudo: pseudo.clone(), avatar: Avatar::depuis(&pseudo) }) {
                // Le nouveau profil devient actif tout seul.
                Ok(_) | Err(_) => return,
            },
        };
        if self.comptes.lock().unwrap().actif.is_none() {
            let _ = self.choisir_compte(Some(&id));
        }
    }

    pub fn squad(&self) -> Vec<PoteEnLigne> {
        self.squad.lock().unwrap().clone()
    }

    // ----- Fiches perso, stats -----

    /// Enregistre ce que le profil actif note sur un jeu.
    pub fn enregistrer_fiche(&self, console: Console, titre: &str, fiche: MaFiche) -> Result<MaFiche, String> {
        let mut fiche = fiche.nettoyer();
        fiche.codes = fiche.codes.into_iter().map(|c| c.verifier(console)).collect::<Result<_, _>>()?;
        let mut toutes = self.fiches_perso.lock().unwrap();
        let cle = cle_jeu(console, titre);
        if fiche.vide() {
            toutes.remove(&cle);
        } else {
            toutes.insert(cle, fiche.clone());
        }
        ecrire_json(&self.fichier_profil("fiches.json"), &*toutes);
        Ok(fiche)
    }

    /// Les options du mod dont ce fichier est la variante (vide sinon).
    pub fn options_mod(&self, chemin: &str) -> Option<(String, String, Vec<triches::OptionMod>)> {
        let id = self.mods_installes.lock().unwrap().mod_du_fichier(Path::new(chemin))?.to_string();
        let cat = self.catalogue_mods.lock().unwrap();
        let m = cat.mods.iter().find(|m| m.id == id)?;
        Some((id, m.nom.clone(), m.options.clone()))
    }

    /// Avant de lancer une variante de mod : si une nouvelle version du mod
    /// existe, on l'installe d'abord (depuis le jeu de base de la bibliothèque).
    pub async fn mettre_a_jour_avant(self: Arc<Self>, chemin: String) -> Result<Option<String>, String> {
        let Some(id) = self.mods_installes.lock().unwrap().mod_du_fichier(Path::new(&chemin)).map(str::to_string) else {
            return Ok(None);
        };
        let Some(m) = self.mods_a_jour().into_iter().find(|m| m.id == id) else { return Ok(None) };
        let base = {
            let biblio = self.derniere.lock().unwrap();
            biblio
                .fiches
                .iter()
                .flat_map(|f| f.variantes.iter())
                .find(|v| v.empreintes.as_ref().map(|e| e.sha1.eq_ignore_ascii_case(&m.base_sha1)).unwrap_or(false))
                .map(|v| v.chemin.to_string_lossy().into_owned())
        };
        let Some(base) = base else {
            return Err(format!("{} a une nouvelle version, mais le jeu de base n'est plus dans ta bibliothèque.", m.nom));
        };
        self.clone().installer_mod(m.id.clone(), base).await?;
        Ok(Some(format!("{} mis à jour en version {}{}", m.nom, m.version, if m.notes.is_empty() { String::new() } else { format!(" : {}", m.notes) })))
    }

    /// Le bilan du profil actif.
    pub fn stats(&self) -> Stats {
        let h = self.historique.lock().unwrap();
        let mut par_console: BTreeMap<Console, u64> = BTreeMap::new();
        let mut par_jeu: BTreeMap<(Console, String), u64> = BTreeMap::new();
        let mut jours = std::collections::BTreeSet::new();
        let mut st = Stats::default();
        for p in &h.parties {
            st.total_s += p.duree_s;
            st.sessions += 1;
            st.plus_longue_s = st.plus_longue_s.max(p.duree_s);
            *par_console.entry(p.console).or_default() += p.duree_s;
            *par_jeu.entry((p.console, p.titre.clone())).or_default() += p.duree_s;
            jours.insert(p.debut_ms / 86_400_000);
        }
        st.jours = jours.len();
        st.par_console = par_console.into_iter().collect();
        st.par_console.sort_by_key(|b| std::cmp::Reverse(b.1));
        let mut top: Vec<_> = par_jeu.into_iter().map(|((c, t), s)| (c, t, s)).collect();
        top.sort_by_key(|b| std::cmp::Reverse(b.2));
        top.truncate(5);
        st.top = top;
        let fiches = self.fiches_perso.lock().unwrap();
        st.finis = fiches.values().filter(|f| matches!(f.statut.as_deref(), Some("fini") | Some("cent"))).count();
        st.cent = fiches.values().filter(|f| f.statut.as_deref() == Some("cent")).count();
        st.favoris = fiches.values().filter(|f| f.favori).count();
        st
    }

    fn ecrire_historique(&self) {
        let _ = self.historique.lock().unwrap().ecrire(&self.fichier_profil("historique.json"));
    }

    /// La partie test de l'assistant : le premier jeu de la console, 30 secondes.
    pub fn partie_test(self: &Arc<Self>, console: Console) -> Result<String, String> {
        let (chemin, titre) = {
            let biblio = self.derniere.lock().unwrap();
            let f = biblio.de(console).next().ok_or_else(|| format!("Aucun jeu {} pour la partie test.", console.nom()))?;
            (f.preferee().chemin.clone(), f.titre.clone())
        };
        let ou = self.emplacements();
        lancement::verifier(console, &ou)?;
        lancement::preparer(console, &ou, &self.profil(console), None).map_err(|e| e.to_string())?;
        let enfant = lancement::commande(console, &chemin, &ou, None)
            .vers_process()
            .spawn()
            .map_err(|e| e.to_string())?;
        *self.partie_test.lock().unwrap() = Some(enfant);
        let moi = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(30));
            if let Some(mut e) = moi.partie_test.lock().unwrap().take() {
                let _ = e.kill();
            }
        });
        Ok(titre)
    }

    pub fn arreter_partie_test(&self) {
        if let Some(mut e) = self.partie_test.lock().unwrap().take() {
            let _ = e.kill();
        }
    }

    // ----- Installation et mises à jour -----

    /// Récupère les versions validées et le catalogue, puis installe ce qui manque.
    pub async fn installer_tout(self: Arc<Self>, app: AppHandle) -> Result<Vec<String>, String> {
        use std::sync::atomic::Ordering;
        if self.installation.swap(true, Ordering::SeqCst) {
            return Err("Une installation est déjà en cours : attends qu'elle se termine.".into());
        }
        let r = self.clone().installer_tout_sans_verrou(app).await;
        self.installation.store(false, Ordering::SeqCst);
        r
    }

    async fn installer_tout_sans_verrou(self: Arc<Self>, app: AppHandle) -> Result<Vec<String>, String> {
        let canal = self.reglages().canal;
        let texte = match telecharger_texte(&canal.url_versions()).await {
            Err(e) if canal == Canal::Stable && e.contains("404") => {
                return Err("Aucune version n'est encore validée pour tout le monde. \
                            Passe sur le canal Bêta dans Réglages pour installer la version de test."
                    .to_string())
            }
            r => r?,
        };
        let validees = Validees::lire(&texte)?;
        if let Ok(t) = telecharger_texte(&Canal::url_catalogue()).await {
            if let Ok(c) = Catalogue::lire(&t) {
                let _ = fs::write(self.donnees.join("catalogue.json"), &t);
                *self.catalogue.lock().unwrap() = c;
            }
        }
        if let Ok(t) = telecharger_texte(&format!("{}/mods.json", squad_retro::versions::BASE_MANIFESTES)).await {
            if let Ok(c) = CatalogueMods::lire(&t) {
                ecrire_json(&self.donnees.join("mods-catalogue.json"), &c);
                *self.catalogue_mods.lock().unwrap() = c;
            }
        }
        let ou = self.emplacements();
        let mut actions = validees.a_faire(&Etat::charger(&ou).versions());
        // Un composant à la bonne version mais abîmé est réinstallé.
        for nom in installation::a_reparer(&ou) {
            let deja = actions.iter().any(|a| matches!(a, Action::Installer { nom: n, .. } | Action::MettreAJour { nom: n, .. } if *n == nom));
            if let (false, Some(composant)) = (deja, validees.composants.get(&nom)) {
                actions.push(Action::Installer { nom, composant: composant.clone() });
            }
        }
        // Les cores vont dans le dossier de RetroArch : RetroArch d'abord.
        actions.sort_by_key(|a| match a {
            Action::Installer { nom, .. } | Action::MettreAJour { nom, .. } => (nom != "retroarch", nom.clone()),
        });
        // Sunshine, Moonlight, ffmpeg : seulement si la personne s'en sert.
        actions.retain(|a| matches!(a, Action::Installer { nom, .. } | Action::MettreAJour { nom, .. } if self.a_installer(nom)));
        // Avec un RetroArch personnel, on n'installe pas celui de SQUAD.
        if self.reglages().retroarch.is_some() {
            actions.retain(|a| !matches!(a, Action::Installer { nom, .. } | Action::MettreAJour { nom, .. } if nom == "retroarch"));
        }
        let total = actions.len();
        let mut faits = Vec::new();
        for (i, action) in actions.into_iter().enumerate() {
            let (nom, composant) = match action {
                Action::Installer { nom, composant } | Action::MettreAJour { nom, composant, .. } => (nom, composant),
            };
            let progres = |etape: &str| {
                let _ = app.emit(
                    "retro-installation",
                    ProgresInstallation { composant: nom.clone(), etape: etape.into(), fait: i, total },
                );
            };
            progres("Téléchargement");
            let octets = telecharger(&composant.url).await?;
            progres("Installation");
            let ou2 = ou.clone();
            let nom2 = nom.clone();
            tauri::async_runtime::spawn_blocking(move || installation::installer(&nom2, &composant, &octets, &ou2))
                .await
                .map_err(|_| "L'installation a planté.".to_string())??;
            faits.push(nom);
        }
        self.modifier(|r| r.revision = validees.revision);
        let _ = app.emit(
            "retro-installation",
            ProgresInstallation { composant: String::new(), etape: "Terminé".into(), fait: total, total },
        );
        Ok(faits)
    }

    pub fn retour_arriere(&self, nom: &str) -> Result<String, String> {
        installation::retour_arriere(nom, &self.emplacements())
    }

    pub fn integrite(&self) -> BTreeMap<String, Vec<String>> {
        let ou = self.emplacements();
        Etat::charger(&ou)
            .composants
            .keys()
            .map(|n| (n.clone(), installation::verifier_integrite(n, &ou)))
            .collect()
    }

    // ----- Mods -----

    /// Les mods disponibles pour une version d'un jeu.
    pub fn mods_pour(&self, chemin: &str) -> Result<Vec<mods::ModRetro>, String> {
        let (_, _, v) = self.trouver(chemin)?;
        let sha1 = v.empreintes.map(|e| e.sha1).unwrap_or_default();
        Ok(self.catalogue_mods.lock().unwrap().pour(&sha1).into_iter().cloned().collect())
    }

    /// Installe (ou met à jour) un mod sur une version d'un jeu.
    pub async fn installer_mod(self: Arc<Self>, id: String, chemin: String) -> Result<String, String> {
        let (console, _, v) = self.trouver(&chemin)?;
        let m = self
            .catalogue_mods
            .lock()
            .unwrap()
            .mods
            .iter()
            .find(|m| m.id == id)
            .cloned()
            .ok_or("Mod inconnu.")?;
        let patch = telecharger(&m.url).await?;
        let dossier = self.donnees.join("variantes").join(console.dossier());
        let moi = self.clone();
        let fichier = tauri::async_runtime::spawn_blocking(move || {
            let mut installes = moi.mods_installes.lock().unwrap();
            let r = mods::installer(&m, &v.chemin, &patch, &dossier, &mut installes);
            let _ = installes.ecrire(&moi.donnees.join("variantes").join("mods.json"));
            r
        })
        .await
        .map_err(|_| "L'installation du mod a planté.".to_string())??;
        Ok(fichier.to_string_lossy().into_owned())
    }

    /// Les mods installés qui ont une nouvelle version au catalogue.
    pub fn mods_a_jour(&self) -> Vec<mods::ModRetro> {
        let cat = self.catalogue_mods.lock().unwrap();
        self.mods_installes.lock().unwrap().a_mettre_a_jour(&cat).into_iter().cloned().collect()
    }

    pub fn mod_retour_arriere(&self, id: &str) -> Result<String, String> {
        let mut installes = self.mods_installes.lock().unwrap();
        let r = mods::retour_arriere(id, &mut installes);
        let _ = installes.ecrire(&self.donnees.join("variantes").join("mods.json"));
        r
    }

    // ----- Outils -----

    pub fn diagnostic(&self, version_app: &str) -> String {
        diagnostic::rapport(&self.emplacements(), version_app, &self.erreurs.lock().unwrap())
    }

    pub fn exporter(&self, vers: &Path) -> Result<(), String> {
        if let Some(f) = &self.fichier {
            let _ = fs::copy(f, self.donnees.join("retro.json"));
        }
        let octets = sauvegarde::exporter(&self.donnees)?;
        fs::write(vers, octets).map_err(|e| e.to_string())
    }

    pub fn restaurer(&self, depuis: &Path) -> Result<usize, String> {
        let octets = fs::read(depuis).map_err(|e| e.to_string())?;
        let n = sauvegarde::restaurer(&octets, &self.donnees)?;
        if let Some(f) = &self.fichier {
            let copie = self.donnees.join("retro.json");
            if copie.is_file() {
                let _ = fs::copy(&copie, f);
                *self.reglages.lock().unwrap() = lire_json(f);
            }
        }
        *self.profils.lock().unwrap() = lire_json(&self.donnees.join("profils.json"));
        self.charger_profil();
        Ok(n)
    }

    /// Compresse une image disque (RVZ ou CHD). L'original reste en place.
    pub fn convertir(&self, chemin: &str) -> Result<String, String> {
        let (console, _, v) = self.trouver(chemin)?;
        let ou = self.emplacements();
        let (commande, sortie) = lancement::conversion(console, &v.chemin, &ou)
            .ok_or("Ce fichier est déjà compressé ou ne se compresse pas.")?;
        if !commande.programme.is_file() {
            return Err("L'outil de compression n'est pas installé : lance l'installation des émulateurs.".into());
        }
        let statut = commande.vers_process().status().map_err(|e| e.to_string())?;
        if !statut.success() || !sortie.is_file() {
            return Err("La compression a échoué : l'original n'a pas été touché.".into());
        }
        Ok(sortie.to_string_lossy().into_owned())
    }

    // ----- Room et netplay -----

    fn place(&self, chemin: &str) -> Result<(Console, String, Place), String> {
        let (console, titre, v) = self.trouver(chemin)?;
        let sha1 = Self::empreinte(&v)?;
        Ok((
            console,
            titre,
            Place { pseudo: self.pseudo(), pret: false, versions: Etat::charger(&self.emplacements()).versions(), sha1, avatar: Some(self.avatar()), port: None, spectateur: false },
        ))
    }

    /// Ouvre une room pour ce jeu. Retourne le lien d'invitation.
    pub fn heberger(self: &Arc<Self>, app: AppHandle, chemin: &str, max: usize, mot_de_passe: Option<String>, adresse: String) -> Result<String, String> {
        self.quitter_room();
        let (console, titre, place) = self.place(chemin)?;
        sans_jeu_en_ligne(console)?;
        let port_jeu = match console.moteur() {
            squad_retro::Moteur::Dolphin => netplay::PORT_DOLPHIN,
            _ => netplay::PORT_RETROARCH,
        };
        let id = format!("{:x}", room_reseau::maintenant_ms());
        let room = Room::nouvelle(&id, console, &titre, place.clone(), max, mot_de_passe.is_some());
        let room_initiale = room.clone();
        let session = Session { role: Role::Heberger { port: port_jeu }, pseudo: self.pseudo(), mot_de_passe: mot_de_passe.clone(), relais: None, port_manette: Some(1), spectateur: false };
        *self.prevue.lock().unwrap() = Some((chemin.to_string(), session));
        let moi = self.clone();
        let app2 = app.clone();
        let serveur = ServeurRoom::ouvrir(room, room_reseau::PORT_ROOM, mot_de_passe, move |room, dans| {
            moi.sur_room(&app2, room, dans);
        })?;
        *self.serveur.lock().unwrap() = Some(serveur.clone());
        // Avec un relais, personne n'a de port à ouvrir (la partie RetroArch y passe aussi).
        let jeu_par_relais = matches!(console.moteur(), squad_retro::Moteur::Retroarch { .. }).then_some(port_jeu);
        let relais = match self.ouvrir_relais(&id, jeu_par_relais) {
            Ok(r) => r,
            Err(e) => {
                self.quitter_room();
                return Err(e);
            }
        };
        let lien = Invitation { room: id, console, titre, adresse, port: room_reseau::PORT_ROOM, privee: self.prevue_privee(), sha1: Some(place.sha1.clone()), relais }.lien();
        *self.room_ouverte.lock().unwrap() = Some((lien.clone(), room_initiale));
        serveur.diffuser();
        let _ = app.emit("retro-room-ouverte", ());
        Ok(lien)
    }

    fn prevue_privee(&self) -> bool {
        self.prevue.lock().unwrap().as_ref().map(|(_, s)| s.mot_de_passe.is_some()).unwrap_or(false)
    }

    /// Rejoint une room avec un lien d'invitation, pour la version du jeu choisie.
    pub fn rejoindre(self: &Arc<Self>, app: AppHandle, lien: &str, chemin: &str, mot_de_passe: Option<String>, spectateur: bool) -> Result<(), String> {
        self.quitter_room();
        let inv = Invitation::lire_partout(lien)?;
        let (console, _, mut place) = self.place(chemin)?;
        sans_jeu_en_ligne(console)?;
        place.spectateur = spectateur;
        if console != inv.console {
            return Err(format!("Cette room est pour la {}, pas la {}.", inv.console.nom(), console.nom()));
        }
        let port_jeu = match console.moteur() {
            squad_retro::Moteur::Dolphin => netplay::PORT_DOLPHIN,
            _ => netplay::PORT_RETROARCH,
        };
        // Par le relais, RetroArch se connecte à une passerelle locale.
        let (adresse_jeu, port_jeu) = match (&inv.relais, console.moteur()) {
            (Some(r), squad_retro::Moteur::Retroarch { .. }) => ("127.0.0.1".to_string(), self.passerelle_jeu(r, &inv.room)?),
            _ => (inv.adresse.clone(), port_jeu),
        };
        let session = Session {
            role: Role::Rejoindre { adresse: adresse_jeu, port: port_jeu },
            pseudo: self.pseudo(),
            mot_de_passe: mot_de_passe.clone(),
            relais: None,
            port_manette: None,
            spectateur,
        };
        *self.prevue.lock().unwrap() = Some((chemin.to_string(), session));
        let moi = self.clone();
        let sur_nouvelle = move |n| match n {
            Nouvelle::Room { room, dans_ms } => moi.sur_room(&app, &room, dans_ms),
            Nouvelle::Refus { raison } => {
                let _ = app.emit("retro-room-refus", raison);
            }
        };
        let client = match &inv.relais {
            Some(r) => ClientRoom::rejoindre_par_relais(r, &inv.room, place, mot_de_passe, sur_nouvelle)?,
            None => ClientRoom::rejoindre(&inv.adresse, inv.port, place, mot_de_passe, sur_nouvelle)?,
        };
        *self.client.lock().unwrap() = Some(client);
        Ok(())
    }

    /// Chaque changement de la room : la fenêtre est prévenue, et le jeu se
    /// lance chez chacun à la fin du compte à rebours.
    fn sur_room(self: &Arc<Self>, app: &AppHandle, room: &Room, dans_ms: Option<u64>) {
        self.noter_croises(room);
        public::noter_room(room);
        if room.hote == self.pseudo() && self.serveur.lock().unwrap().is_some() {
            let mut ouverte = self.room_ouverte.lock().unwrap();
            if let Some((_, r)) = ouverte.as_mut() {
                *r = room.clone();
            }
        }
        // Le port manette choisi dans le salon part avec la session prévue.
        let moi_pseudo = self.pseudo();
        if let Some((_, session)) = self.prevue.lock().unwrap().as_mut() {
            if let Some(p) = room.places.iter().find(|p| p.pseudo == moi_pseudo) {
                session.port_manette = p.port;
            }
        }
        let _ = app.emit("retro-room", serde_json::json!({ "room": room, "dans_ms": dans_ms }));
        if let Some(ms) = dans_ms {
            let moi = self.clone();
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                let prevue = moi.prevue.lock().unwrap().take();
                if let Some((chemin, session)) = prevue {
                    // Les invités partent une seconde après l'hôte, le temps qu'il écoute.
                    if matches!(session.role, Role::Rejoindre { .. }) {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    if let Err(e) = moi.lancer(&chemin, Some(session), Some(app.clone())) {
                        let _ = app.emit("retro-room-refus", e);
                    }
                }
            });
        }
    }

    /// Un message dans le chat de la room.
    pub fn dire(&self, texte: &str) -> Result<(), String> {
        if let Some(s) = self.serveur.lock().unwrap().as_ref() {
            s.dire_hote(texte);
            return Ok(());
        }
        match self.client.lock().unwrap().as_ref() {
            Some(c) => c.dire(texte),
            None => Err("Tu n'es dans aucune room.".into()),
        }
    }

    pub fn choisir_port(&self, port: u8) -> Result<(), String> {
        if let Some(s) = self.serveur.lock().unwrap().as_ref() {
            return s.port_hote(port);
        }
        match self.client.lock().unwrap().as_ref() {
            Some(c) => c.choisir_port(port),
            None => Err("Tu n'es dans aucune room.".into()),
        }
    }

    /// L'hôte retire un joueur de la room (il ne peut plus revenir).
    pub fn exclure(&self, pseudo: &str) -> Result<(), String> {
        match self.serveur.lock().unwrap().as_ref() {
            Some(s) if s.exclure(pseudo) => Ok(()),
            Some(_) => Err(format!("{pseudo} n'est pas dans la room.")),
            None => Err("Seul l'hôte peut retirer quelqu'un.".into()),
        }
    }

    /// L'hôte garde (ou libère) une place pour un pote.
    pub fn reserver(&self, pseudo: &str) -> Result<(), String> {
        match self.serveur.lock().unwrap().as_ref() {
            Some(s) => s.reserver(pseudo),
            None => Err("Seul l'hôte réserve des places.".into()),
        }
    }

    pub fn pret(&self) -> Result<(), String> {
        if let Some(s) = self.serveur.lock().unwrap().as_ref() {
            s.pret_hote();
            return Ok(());
        }
        match self.client.lock().unwrap().as_ref() {
            Some(c) => c.pret(),
            None => Err("Tu n'es dans aucune room.".into()),
        }
    }

    pub fn lancer_room(&self) -> Result<u64, String> {
        match self.serveur.lock().unwrap().as_ref() {
            Some(s) => s.lancer(),
            None => Err("Seul l'hôte lance la partie.".into()),
        }
    }

    pub fn quitter_room(&self) {
        *self.room_ouverte.lock().unwrap() = None;
        if let Some(s) = self.serveur.lock().unwrap().take() {
            s.fermer();
        }
        if let Some(c) = self.client.lock().unwrap().take() {
            c.quitter();
        }
        *self.prevue.lock().unwrap() = None;
        public::fermer_relais();
    }

    pub fn noter_manettes(&self, noms: Vec<String>) {
        *self.manettes.lock().unwrap() = noms;
    }
}

/// Les étapes de l'assistant, avec le profil actuel.
#[derive(Serialize)]
pub struct Assistant {
    pub etapes: Vec<Etape>,
    pub profil: Profil,
    pub mapping: manettes::Mapping,
}

pub fn assistant(retro: &Retro, console: Console) -> Assistant {
    let profil = retro.profil(console);
    let mapping = profil.mapping.clone().unwrap_or_else(|| manettes::Mapping::par_defaut(console));
    Assistant { etapes: manettes::etapes(console), profil, mapping }
}

/// Les adresses autorisées au téléchargement : le dépôt Squad-retro et les
/// sites officiels des émulateurs. Le reste est refusé.
fn adresse_autorisee(url: &str) -> bool {
    const SITES: [&str; 5] = [
        "https://raw.githubusercontent.com/Reskell/",
        "https://github.com/",
        "https://buildbot.libretro.com/",
        "https://dl.dolphin-emu.org/",
        "https://objects.githubusercontent.com/",
    ];
    SITES.iter().any(|s| url.starts_with(s))
}

/// Au-delà, on refuse (Dolphin et RetroArch font moins de 200 Mo).
const TAILLE_MAX: u64 = 600 * 1024 * 1024;

async fn telecharger(url: &str) -> Result<Vec<u8>, String> {
    if !adresse_autorisee(url) {
        return Err(format!("Adresse de téléchargement refusée : {url}"));
    }
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(900))
        .user_agent("SQUAD-RETRO")
        .build()
        .map_err(|_| "Téléchargement impossible.".to_string())?;
    let mut reponse = client
        .get(url)
        .send()
        .await
        .map_err(|_| "Pas de connexion : réessaie dans un instant.".to_string())?;
    if !reponse.status().is_success() {
        return Err(format!("Téléchargement refusé ({}) : {url}", reponse.status()));
    }
    if reponse.content_length().is_some_and(|n| n > TAILLE_MAX) {
        return Err("Fichier trop gros.".into());
    }
    let mut octets = Vec::new();
    while let Some(m) = reponse.chunk().await.map_err(|_| "Téléchargement interrompu.".to_string())? {
        if octets.len() as u64 + m.len() as u64 > TAILLE_MAX {
            return Err("Fichier trop gros.".into());
        }
        octets.extend_from_slice(&m);
    }
    Ok(octets)
}

async fn telecharger_texte(url: &str) -> Result<String, String> {
    let octets = telecharger(url).await?;
    String::from_utf8(octets).map_err(|_| "Fichier illisible.".to_string())
}

/// Le fil qui écoute les manettes pour l'assistant : chaque bouton appuyé
/// ou relâché part vers la fenêtre (« retro-manette »).
pub fn demarrer_manettes(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Ok(mut gilrs) = gilrs::Gilrs::new() else { return };
        let noter = |g: &gilrs::Gilrs, app: &AppHandle| {
            let noms = g.gamepads().map(|(_, p)| p.name().to_string()).collect();
            app.state::<Arc<Retro>>().noter_manettes(noms);
            public::noter_batteries(g);
        };
        noter(&gilrs, &app);
        let mut tours: u32 = 0;
        loop {
            // Les batteries baissent doucement : un relevé toutes les 30 s suffit.
            tours = tours.wrapping_add(1);
            if tours.is_multiple_of(3750) {
                public::noter_batteries(&gilrs);
            }
            while let Some(gilrs::Event { id, event, .. }) = gilrs.next_event() {
                let (bouton, appuye) = match event {
                    gilrs::EventType::ButtonPressed(b, _) => (b, true),
                    gilrs::EventType::ButtonReleased(b, _) => (b, false),
                    gilrs::EventType::Connected | gilrs::EventType::Disconnected => {
                        noter(&gilrs, &app);
                        let _ = app.emit("retro-manettes", ());
                        continue;
                    }
                    _ => continue,
                };
                if let Some(b) = bouton_pad(bouton) {
                    let _ = app.emit(
                        "retro-manette",
                        serde_json::json!({ "manette": usize::from(id), "bouton": b, "appuye": appuye }),
                    );
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    });
}

fn bouton_pad(b: gilrs::Button) -> Option<BoutonPad> {
    use gilrs::Button::*;
    Some(match b {
        South => BoutonPad::Sud,
        East => BoutonPad::Est,
        West => BoutonPad::Ouest,
        North => BoutonPad::Nord,
        LeftTrigger => BoutonPad::L1,
        RightTrigger => BoutonPad::R1,
        LeftTrigger2 => BoutonPad::L2,
        RightTrigger2 => BoutonPad::R2,
        LeftThumb => BoutonPad::L3,
        RightThumb => BoutonPad::R3,
        Start => BoutonPad::Start,
        Select => BoutonPad::Select,
        DPadUp => BoutonPad::Haut,
        DPadDown => BoutonPad::Bas,
        DPadLeft => BoutonPad::Gauche,
        DPadRight => BoutonPad::Droite,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ne_lance_que_les_jeux_scannes() {
        let dir = std::env::temp_dir().join(format!("squad-retro-test-{}", std::process::id()));
        let snes = dir.join("jeux").join("snes");
        fs::create_dir_all(&snes).unwrap();
        fs::write(snes.join("Jeu (France).sfc"), b"x").unwrap();

        let retro = Arc::new(Retro::charger(Some(dir.join("app"))));
        assert!(retro.lancer("C:/Windows/System32/calc.exe", None, None).is_err());

        retro.choisir_dossier_jeux(&dir.join("jeux"));
        let fiches = retro.scanner().unwrap();
        assert_eq!(fiches.len(), 1);
        assert_eq!(fiches[0].titre, "Jeu");

        // Trouvé par le scan, mais les émulateurs ne sont pas installés : message clair.
        let erreur = retro.lancer(&fiches[0].variantes[0].chemin, None, None).unwrap_err();
        assert!(erreur.contains("installation des émulateurs"));
        assert!(retro.diagnostic("test").contains("installation des émulateurs"));

        // Les réglages survivent à un redémarrage.
        retro.choisir_pseudo("Swift");
        let relu = Retro::charger(Some(dir.join("app")));
        assert!(relu.reglages().dossier_jeux.is_some());
        assert_eq!(relu.reglages().pseudo.as_deref(), Some("Swift"));
        // La jaquette d'un jeu SNES vient des miniatures libretro.
        assert!(fiches[0].jaquette.contains("Super%20Nintendo"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn profils_theme_et_plaza() {
        let dir = std::env::temp_dir().join(format!("squad-retro-profils-{}", std::process::id()));
        let retro = Retro::charger(Some(dir.clone()));
        let c = retro
            .enregistrer_compte(Compte { id: String::new(), pseudo: "Vesper".into(), avatar: Avatar { tenue: 4, ..Default::default() } })
            .unwrap();
        // Un nouveau profil devient le profil actif, et son pseudo le pseudo en ligne.
        assert_eq!(retro.etat().comptes.actif.as_deref(), Some(c.id.as_str()));
        assert_eq!(retro.reglages().pseudo.as_deref(), Some("Vesper"));
        assert_eq!(retro.avatar().tenue, 4);
        retro.choisir_theme(Some("gamecube".into()), true, false, true);
        retro.choisir_theme(Some("<script>".into()), true, false, true);
        assert_eq!(retro.reglages().theme, None);
        retro.choisir_theme(Some("wii".into()), true, true, false);

        let place = |p: &str| Place { pseudo: p.into(), pret: false, versions: Default::default(), sha1: String::new(), avatar: None, port: None, spectateur: false };
        let room = Room {
            id: "r".into(),
            console: Console::Gamecube,
            titre: "Mario Party 6".into(),
            sha1: String::new(),
            hote: "Bront".into(),
            max: 4,
            privee: false,
            places: vec![place("Bront"), place("Vesper")],
            etat: netplay::Etat::Attente,
            messages: Vec::new(),
            exclus: Vec::new(),
            reserves: Vec::new(),
        };
        retro.noter_croises(&room);
        let croises = retro.croises();
        assert_eq!(croises.len(), 1);
        assert_eq!(croises[0].pseudo, "Bront");

        let relu = Retro::charger(Some(dir.clone()));
        assert_eq!(relu.etat().comptes.liste.len(), 1);
        assert_eq!(relu.reglages().theme.as_deref(), Some("wii"));
        assert!(relu.reglages().muet);
        assert_eq!(relu.croises().len(), 1);
        relu.supprimer_compte(&c.id);
        assert!(relu.etat().comptes.liste.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn adresses() {
        assert!(adresse_autorisee("https://buildbot.libretro.com/stable/x.7z"));
        assert!(!adresse_autorisee("https://exemple.com/virus.exe"));
        assert!(!adresse_autorisee("http://buildbot.libretro.com/x"));
    }

    #[test]
    fn fiches_perso_codes_et_stats() {
        let dir = std::env::temp_dir().join(format!("squad-retro-fiches-{}", std::process::id()));
        let retro = Retro::charger(Some(dir.clone()));
        retro.enregistrer_compte(Compte { id: String::new(), pseudo: "Swift".into(), avatar: Avatar::default() }).unwrap();
        let mauvais = MaFiche { codes: vec![Code { nom: "x".into(), format: triches::FormatCode::Retroarch, lignes: vec!["rm -rf /".into()], actif: true }], ..Default::default() };
        assert!(retro.enregistrer_fiche(Console::Snes, "Super Mario World", mauvais).is_err());
        let f = MaFiche {
            statut: Some("cent".into()),
            favori: true,
            etiquettes: vec![" coop ".into(), "coop".into(), "".into()],
            codes: vec![Code { nom: "Vies".into(), format: triches::FormatCode::Gecko, lignes: vec!["SXIOPO".into()], actif: true }],
            reglages: ReglagesJeu { volume: Some(40), ..Default::default() },
            ..Default::default()
        };
        let f = retro.enregistrer_fiche(Console::Snes, "Super Mario World", f).unwrap();
        assert_eq!(f.etiquettes, vec!["coop"]);
        assert_eq!(f.codes[0].format, triches::FormatCode::Retroarch);
        let st = retro.stats();
        assert_eq!((st.finis, st.cent, st.favoris), (1, 1, 1));
        // Les codes partent dans le fichier de triches du core.
        retro.ecrire_codes(Console::Snes, Path::new("/jeux/snes/Super Mario World (Europe).sfc"), &f).unwrap();
        let cht = retro.emplacements().configs().join("cheats").join("Snes9x").join("Super Mario World (Europe).cht");
        assert!(fs::read_to_string(cht).unwrap().contains("SXIOPO"));
        // Un autre profil a ses propres fiches.
        retro.enregistrer_compte(Compte { id: String::new(), pseudo: "Lucie".into(), avatar: Avatar::default() }).unwrap();
        assert_eq!(retro.stats().favoris, 0);
        let relu = Retro::charger(Some(dir.clone()));
        assert_eq!(relu.stats().favoris, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lien_avec_le_site() {
        let dir = std::env::temp_dir().join(format!("squad-retro-site-{}", std::process::id()));
        let retro = Retro::charger(Some(dir.clone()));
        // Le compte SQUAD connecté devient un profil, actif s'il n'y en avait pas.
        retro.noter_squad(Some("Jerem".into()), vec![
            PoteEnLigne { pseudo: "Flo".into(), titre: Some("Valheim".into()), ..Default::default() },
            PoteEnLigne { pseudo: "Pirate".into(), room_lien: Some("https://exemple.com".into()), ..Default::default() },
        ]);
        assert_eq!(retro.reglages().pseudo.as_deref(), Some("Jerem"));
        assert_eq!(retro.squad().len(), 1);
        retro.noter_squad(Some("Jerem".into()), vec![]);
        assert_eq!(retro.etat().comptes.liste.len(), 1);
        // Les parties de moins d'une minute ne partent pas ; les autres attendent le site.
        retro.noter_a_envoyer(PartieRetro { id: "retro-1".into(), console: Console::Gamecube, titre: "Mario Party 6".into(), started_at: 0, ended_at: 30_000 });
        retro.noter_a_envoyer(PartieRetro { id: "retro-2".into(), console: Console::Gamecube, titre: "Mario Party 6".into(), started_at: 0, ended_at: 3_600_000 });
        assert_eq!(retro.parties_a_envoyer().len(), 1);
        retro.parties_envoyees(&["retro-2".into()]);
        assert!(retro.parties_a_envoyer().is_empty());
        assert!(retro.room_publique().is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
