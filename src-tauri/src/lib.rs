//! SQUAD — l'app de bureau.
//!
//! La fenêtre affiche le site SQUAD//LOG en ligne : le site reste le
//! cerveau, l'app ne réaffiche jamais ses propres versions des pages. Elle
//! ajoute seulement ce qui demande la machine :
//! - les jeux Steam installés (steam.rs), que le site propose d'importer ;
//! - les parties jouées (parties.rs), que le site enregistre — ce qui
//!   marque aussi la présence aux soirées ;
//! - les jeux hors Steam (hors_steam.rs) : un programme choisi par la
//!   personne, que l'app lance et reconnaît ;
//! - le mode invisible (reglages.rs) : la bande ne voit plus à quoi on joue ;
//! - le compagnon LoL (lol.rs) : une seconde fenêtre, ouverte avec le client
//!   LoL, qui lit la sélection des champions et la partie en cours ;
//! - SQUAD//JOIN : « Allumer » le serveur de la bande hébergé ici
//!   (serveurs.rs, docker start) ;
//! - le Garage en un clic : installer et retirer les mods de la bande dans
//!   le dossier d'un jeu (mods.rs) ;
//! - une icône dans la barre des tâches, le lancement avec Windows, et les
//!   liens externes renvoyés vers le navigateur (liens.rs) ;
//! - SQUAD//RETRO (retro.rs) : les jeux rétro de la personne (émulateurs
//!   installés et mis à jour tout seuls, assistant manette, room netplay),
//!   dans sa fenêtre ouverte depuis l'icône ;
//! - les mises à jour, téléchargées et installées toutes seules depuis les
//!   versions publiées sur GitHub.
//!
//! Le même code donne aussi « SQUAD Compagnon », le compagnon LoL seul
//! (compilé avec SQUAD_COMPAGNON_SEUL, voir tauri.compagnon.conf.json) :
//! pas de fenêtre SQUAD, seulement celle du compagnon et l'icône.

mod hors_steam;
mod liens;
mod lol;
mod mods;
mod parties;
mod reglages;
mod retro;
mod retro_commandes;
mod serveur_local;
mod serveurs;
mod steam;

use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::NewWindowResponse,
    AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_updater::UpdaterExt;

/// Un relevé des programmes lancés toutes les 30 secondes : assez fin pour
/// la règle des 15 minutes de présence, invisible pour le processeur.
const INTERVALLE: Duration = Duration::from_secs(30);
/// Relire la liste des jeux installés toutes les 20 relevés (10 minutes),
/// pour reconnaître un jeu installé pendant que l'app tourne.
const RELIRE_LES_JEUX_TOUS_LES: u32 = 20;
/// Passé par Windows quand l'app démarre avec la session : elle se lance
/// alors cachée dans la barre des tâches, sans ouvrir de fenêtre.
const ARG_DEMARRAGE: &str = "--au-demarrage";
/// Première recherche de mise à jour peu après le démarrage, puis toutes
/// les heures : l'app reste souvent ouverte des jours entiers, une version
/// publiée le soir arrive ainsi dans l'heure.
const PREMIERE_RECHERCHE: Duration = Duration::from_secs(10);
const ENTRE_DEUX_RECHERCHES: Duration = Duration::from_secs(60 * 60);
/// Le serveur des mises à jour injoignable (réseau pas encore prêt) : nouvel essai.
const NOUVEL_ESSAI: Duration = Duration::from_secs(2 * 60);
/// Vrai pour « SQUAD Compagnon », le compagnon LoL téléchargé seul : la
/// publication le compile avec la variable SQUAD_COMPAGNON_SEUL.
const SEUL: bool = option_env!("SQUAD_COMPAGNON_SEUL").is_some();
/// Le nom affiché dans les messages : celui de l'app installée.
const NOM: &str = if SEUL { "SQUAD Compagnon" } else { "SQUAD" };

/// Ramène la fenêtre au premier plan, qu'elle soit cachée ou réduite.
fn montrer(app: &AppHandle) {
    if SEUL {
        let _ = creer_le_compagnon(app);
        return;
    }
    if let Some(fenetre) = app.get_webview_window("main") {
        let _ = fenetre.show();
        let _ = fenetre.unminimize();
        let _ = fenetre.set_focus();
    }
}

/// Ouvre une adresse dans le navigateur habituel de la personne.
fn ouvrir_dans_le_navigateur(url: &Url) {
    let _ = tauri_plugin_opener::open_url(url.as_str(), None::<&str>);
}

fn reste_dans_la_fenetre(url: &Url) -> bool {
    liens::reste_dans_la_fenetre(url.scheme(), url.host_str().unwrap_or(""), url.path())
}

/// Les jeux Steam installés sur ce PC. L'app ne fait que lire : c'est le
/// site qui montre la liste, fait valider, et écrit dans la base avec le
/// compte de la personne — l'app n'a jamais besoin de sa session.
#[tauri::command]
async fn jeux_installes() -> Vec<steam::JeuInstalle> {
    steam::jeux_installes()
}

/// Les parties finies que le site n'a pas encore enregistrées.
#[tauri::command]
fn parties_a_envoyer(carnet: tauri::State<'_, parties::Parties>) -> Vec<parties::Partie> {
    carnet.a_envoyer()
}

/// Le site confirme avoir enregistré ces parties : l'app les oublie.
#[tauri::command]
fn parties_envoyees(carnet: tauri::State<'_, parties::Parties>, ids: Vec<String>) {
    carnet.envoyees(&ids)
}

/// Les jeux qui tournent en ce moment : le site les annonce à la bande
/// (« en jeu »), sauf en mode invisible.
#[tauri::command]
fn parties_en_cours(carnet: tauri::State<'_, parties::Parties>, retro: EtatRetro<'_>) -> Vec<parties::Partie> {
    let mut liste = carnet.en_cours();
    // Un jeu lancé depuis SQUAD//RETRO compte aussi : la bande voit « en jeu ».
    if let Some((console, titre, debut)) = retro.en_cours() {
        liste.push(parties::Partie {
            id: format!("retro-{debut}"),
            appid: None,
            game_id: None,
            title: format!("{titre} ({})", console.nom()),
            started_at: debut as i64,
            ended_at: parties::maintenant_ms(),
        });
    }
    liste
}

/// Les parties SQUAD//RETRO finies, que le site enregistre (retro_sessions).
#[tauri::command]
fn retro_parties_a_envoyer(retro: EtatRetro<'_>) -> Vec<retro::PartieRetro> {
    retro.parties_a_envoyer()
}

#[tauri::command]
fn retro_parties_envoyees(retro: EtatRetro<'_>, ids: Vec<String>) {
    retro.parties_envoyees(&ids)
}

/// La room SQUAD//RETRO ouverte sur ce PC (le site l'annonce à la bande).
#[tauri::command]
fn retro_room_publique(retro: EtatRetro<'_>) -> Option<retro::RoomPublique> {
    retro.room_publique()
}

/// Le site transmet qui est en ligne dans la bande (pour la plaza) et le
/// pseudo du compte SQUAD connecté (qui devient un profil SQUAD//RETRO).
#[tauri::command]
fn retro_squad(app: AppHandle, retro: EtatRetro<'_>, moi: Option<String>, potes: Vec<retro::PoteEnLigne>) {
    retro.noter_squad(moi, potes);
    let _ = app.emit("retro-squad", ());
}

/// Lire la bande depuis la fenêtre SQUAD//RETRO.
#[tauri::command]
fn retro_squad_en_ligne(retro: EtatRetro<'_>) -> Vec<retro::PoteEnLigne> {
    retro.squad()
}

/// « Rejoindre » une room depuis le site : ouvre SQUAD//RETRO sur l'invitation.
#[tauri::command]
fn retro_ouvrir_invitation(app: AppHandle, lien: String) -> Result<(), String> {
    envoyer_invitation(&app, &lien)
}

/// Ouvre SQUAD//RETRO sur une invitation (lien direct ou lien web).
fn envoyer_invitation(app: &AppHandle, lien: &str) -> Result<(), String> {
    let lien = squad_retro::netplay::Invitation::lire_partout(lien)
        .map_err(|_| "Ce lien n'est pas une invitation SQUAD//RETRO.".to_string())?
        .lien();
    ouvrir_retro(app).map_err(|e| e.to_string())?;
    // La fenêtre vient peut-être de s'ouvrir : on lui laisse le temps d'écouter.
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let _ = app2.emit("retro-invitation", lien);
    });
    Ok(())
}

/// Le mode invisible est-il coché dans le menu de l'icône ?
#[tauri::command]
fn presence_invisible(reglages: tauri::State<'_, reglages::Reglages>) -> bool {
    reglages.invisible()
}

/// Le compagnon LoL : la phase du client, la sélection des champions, la
/// partie en cours. Le client vient peut-être d'ouvrir : on relit les
/// programmes au besoin (au plus toutes les 5 secondes).
#[tauri::command]
async fn lol_etat(app: AppHandle) -> lol::EtatLol {
    let suivi = app.state::<lol::Lol>();
    if suivi.scan_du() {
        let mut systeme = sysinfo::System::new();
        let programmes = parties::programmes(&mut systeme);
        suivi.noter(lol::acces_client(&programmes));
    }
    suivi.etat().await
}

/// Importe une page de runes dans le client LoL (bouton du compagnon).
#[tauri::command]
async fn lol_importer_runes(app: AppHandle, page: lol::PageDeRunes) -> Result<(), String> {
    app.state::<lol::Lol>().importer_runes(&page).await
}

/// Choisit les sorts d'invocateur pendant la sélection (bouton du compagnon).
#[tauri::command]
async fn lol_importer_sorts(app: AppHandle, premier: u32, second: u32) -> Result<(), String> {
    app.state::<lol::Lol>().importer_sorts(premier, second).await
}

/// Range un set d'objets « SQUAD · … » dans le client LoL (bouton du compagnon).
#[tauri::command]
async fn lol_importer_objets(
    app: AppHandle,
    titre: String,
    champion: u32,
    blocs: Vec<lol::BlocObjets>,
) -> Result<(), String> {
    app.state::<lol::Lol>().importer_objets(&titre, champion, &blocs).await
}

/// Ouvre (ou ramène devant) la fenêtre du compagnon LoL.
#[tauri::command]
async fn ouvrir_compagnon(app: AppHandle) -> Result<(), String> {
    creer_le_compagnon(&app).map_err(|e| e.to_string())
}

/// Les jeux hors Steam associés sur ce PC (sans leur chemin complet).
#[tauri::command]
fn jeux_hors_steam(hs: tauri::State<'_, hors_steam::HorsSteam>) -> Vec<hors_steam::LienVisible> {
    hs.visibles()
}

/// Ouvre la fenêtre « Ouvrir » de Windows pour choisir le programme d'un
/// jeu. Rien si la personne annule.
#[tauri::command]
async fn choisir_programme(app: AppHandle) -> Option<hors_steam::Choix> {
    let fichier = app
        .dialog()
        .file()
        .set_title("Le programme qui lance le jeu")
        .add_filter("Programme", &["exe"])
        .blocking_pick_file()?;
    let chemin = fichier.into_path().ok()?;
    app.state::<hors_steam::HorsSteam>().retenir_choix(&chemin.to_string_lossy());
    Some(hors_steam::choix(&chemin))
}

/// Associe le programme choisi à la fiche d'un jeu.
#[tauri::command]
fn associer_jeu_hors_steam(
    hs: tauri::State<'_, hors_steam::HorsSteam>,
    game_id: String,
    title: String,
    chemin: String,
    instance_prism: Option<String>,
) -> Result<hors_steam::LienVisible, String> {
    hs.associer(hors_steam::Lien { game_id, title, chemin, instance_prism })
}

#[tauri::command]
fn retirer_jeu_hors_steam(hs: tauri::State<'_, hors_steam::HorsSteam>, game_id: String) {
    hs.retirer(&game_id)
}

/// Lance un jeu hors Steam associé, et le connecte à un serveur quand son
/// launcher sait le faire (Prism Launcher pour Minecraft).
#[tauri::command]
fn lancer_jeu_hors_steam(
    hs: tauri::State<'_, hors_steam::HorsSteam>,
    game_id: String,
    serveur: Option<String>,
) -> Result<(), String> {
    let lien = hs
        .trouver(&game_id)
        .ok_or_else(|| "Ce jeu n'est pas associé sur ce PC.".to_string())?;
    let chemin = Path::new(&lien.chemin);
    let mut commande = std::process::Command::new(chemin);
    commande.args(hors_steam::arguments(&lien, serveur.as_deref()));
    if let Some(dossier) = chemin.parent() {
        commande.current_dir(dossier);
    }
    commande
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Impossible de lancer {} : {e}", hors_steam::nom_du_programme(chemin)))
}

/// « Allumer » un serveur de la bande hébergé sur ce PC (docker start).
#[tauri::command]
async fn serveur_allumer(conteneur: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || serveurs::allumer(&conteneur))
        .await
        .map_err(|_| "L'allumage a planté.".to_string())?
}

/// Le dossier d'un jeu sur ce PC : Steam (par son appid), sinon le dossier
/// du programme associé dans PLAY.
fn dossier_du_jeu(app: &AppHandle, appid: Option<u32>, game_id: &str) -> Option<PathBuf> {
    if let Some(appid) = appid {
        if let Some((_, dossier)) = steam::jeux_et_dossiers().into_iter().find(|(jeu, _)| jeu.appid == appid) {
            return Some(dossier);
        }
    }
    app.state::<hors_steam::HorsSteam>()
        .trouver(game_id)
        .and_then(|lien| Path::new(&lien.chemin).parent().map(Path::to_path_buf))
}

/// Installe un paquet du Garage : téléchargé, vérifié, décompressé dans le
/// dossier du jeu (voir mods.rs).
#[tauri::command]
async fn mod_installer(app: AppHandle, paquet: mods::Paquet) -> Result<mods::Visible, String> {
    let dossier = dossier_du_jeu(&app, paquet.appid, &paquet.game_id).ok_or_else(|| {
        "Jeu introuvable sur ce PC : installe-le (ou associe son programme dans PLAY), puis réessaie.".to_string()
    })?;
    let octets = mods::telecharger(&paquet.url, paquet.taille).await?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || app2.state::<mods::Mods>().installer(&paquet, &octets, &dossier))
        .await
        .map_err(|_| "L'installation a planté.".to_string())?
}

/// Retire un paquet et remet les fichiers qu'il avait remplacés.
#[tauri::command]
async fn mod_desinstaller(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<mods::Mods>().desinstaller(&id))
        .await
        .map_err(|_| "La désinstallation a planté.".to_string())?
}

/// Les paquets installés sur ce PC.
#[tauri::command]
fn mods_installes(mods: tauri::State<'_, mods::Mods>) -> Vec<mods::Visible> {
    mods.visibles()
}

// ----- SQUAD//RETRO (retro.rs) -----

type EtatRetro<'a> = tauri::State<'a, std::sync::Arc<retro::Retro>>;

/// Tout l'état de SQUAD//RETRO : réglages, consoles prêtes ou non, versions.
#[tauri::command]
fn retro_etat(retro: EtatRetro<'_>) -> retro::EtatVisible {
    retro.etat()
}

/// Ouvre la fenêtre de Windows pour choisir le dossier des jeux rétro.
#[tauri::command]
async fn retro_choisir_dossier(app: AppHandle) -> Option<String> {
    let dossier = app
        .dialog()
        .file()
        .set_title("Le dossier de tes jeux rétro (avec nes, snes…)")
        .blocking_pick_folder()?;
    let chemin = dossier.into_path().ok()?;
    app.state::<std::sync::Arc<retro::Retro>>().choisir_dossier_jeux(&chemin);
    Some(chemin.to_string_lossy().into_owned())
}

/// Utiliser un RetroArch déjà installé (ou revenir à celui de SQUAD : `oublier`).
#[tauri::command]
async fn retro_choisir_retroarch(app: AppHandle, oublier: Option<bool>) -> Option<String> {
    let retro = app.state::<std::sync::Arc<retro::Retro>>().inner().clone();
    if oublier.unwrap_or(false) {
        retro.choisir_retroarch(None);
        return None;
    }
    let fichier = app
        .dialog()
        .file()
        .set_title("RetroArch (retroarch.exe)")
        .add_filter("Programme", &["exe"])
        .blocking_pick_file()?;
    let chemin = fichier.into_path().ok()?;
    retro.choisir_retroarch(Some(&chemin));
    Some(chemin.to_string_lossy().into_owned())
}

#[tauri::command]
fn retro_choisir_pseudo(retro: EtatRetro<'_>, pseudo: String) {
    retro.choisir_pseudo(&pseudo)
}

#[tauri::command]
fn retro_enregistrer_compte(retro: EtatRetro<'_>, compte: squad_retro::avatar::Compte) -> Result<squad_retro::avatar::Compte, String> {
    retro.enregistrer_compte(compte)
}

#[tauri::command]
fn retro_supprimer_compte(retro: EtatRetro<'_>, id: String) {
    retro.supprimer_compte(&id)
}

#[tauri::command]
fn retro_choisir_compte(retro: EtatRetro<'_>, id: Option<String>) -> Result<(), String> {
    retro.choisir_compte(id.as_deref())
}

#[tauri::command]
fn retro_choisir_theme(retro: EtatRetro<'_>, theme: Option<String>, clair: bool, muet: bool, entrer_direct: bool) {
    retro.choisir_theme(theme, clair, muet, entrer_direct)
}

#[tauri::command]
async fn retro_connexion_ra(app: AppHandle, utilisateur: String, mot_de_passe: String, hardcore: bool) -> Result<String, String> {
    let retro = app.state::<std::sync::Arc<retro::Retro>>().inner().clone();
    retro.connexion_ra(utilisateur, mot_de_passe, hardcore).await
}

#[tauri::command]
fn retro_ra_classement_reglages(retro: EtatRetro<'_>, cle: Option<String>, bande: Vec<String>) -> Result<(), String> {
    retro.reglages_classement_ra(cle, bande)
}

#[tauri::command]
async fn retro_ra_classement(app: AppHandle) -> Result<Vec<squad_retro::succes::Joueur>, String> {
    let retro = app.state::<std::sync::Arc<retro::Retro>>().inner().clone();
    retro.classement_ra().await
}

#[tauri::command]
fn retro_reglage_ra(retro: EtatRetro<'_>, hardcore: Option<bool>, deconnecter: bool) {
    retro.reglage_ra(hardcore, deconnecter)
}

/// Choisir le dossier de synchronisation des sauvegardes (ou l'oublier).
#[tauri::command]
async fn retro_choisir_synchro(app: AppHandle, oublier: Option<bool>) -> Option<String> {
    let retro = app.state::<std::sync::Arc<retro::Retro>>().inner().clone();
    if oublier == Some(true) {
        retro.choisir_synchro(None);
        return None;
    }
    let dossier = app
        .dialog()
        .file()
        .set_title("Où synchroniser tes sauvegardes (NAS, Google Drive, OneDrive…)")
        .blocking_pick_folder()?;
    let chemin = dossier.into_path().ok()?;
    retro.choisir_synchro(Some(&chemin));
    Some(chemin.to_string_lossy().into_owned())
}

#[tauri::command]
fn retro_synchroniser(retro: EtatRetro<'_>) -> Result<squad_retro::synchro::Bilan, String> {
    retro.synchroniser()
}

/// Ouvre un lien (salon Discord d'un jeu…) dans l'appli qui va avec.
#[tauri::command]
fn retro_ouvrir_lien(app: AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let ok = url.starts_with("https://discord.com/") || url.starts_with("https://discord.gg/") || url.starts_with("discord://") || url.starts_with("https://www.google.com/search?")
        || url == "https://github.com/nefarius/ViGEmBus/releases/latest";
    if !ok {
        return Err("Seuls les liens Discord s'ouvrent depuis SQUAD//RETRO.".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn retro_enregistrer_fiche(retro: EtatRetro<'_>, console: squad_retro::Console, titre: String, fiche: retro::MaFiche) -> Result<retro::MaFiche, String> {
    retro.enregistrer_fiche(console, &titre, fiche)
}

#[tauri::command]
fn retro_options_mod(retro: EtatRetro<'_>, chemin: String) -> Option<(String, String, Vec<squad_retro::triches::OptionMod>)> {
    retro.options_mod(&chemin)
}

#[tauri::command]
async fn retro_avant_lancement(app: AppHandle, chemin: String) -> Result<Option<String>, String> {
    let retro = app.state::<std::sync::Arc<retro::Retro>>().inner().clone();
    retro.mettre_a_jour_avant(chemin).await
}

#[tauri::command]
fn retro_stats(retro: EtatRetro<'_>) -> retro::Stats {
    retro.stats()
}

#[tauri::command]
fn retro_dire(retro: EtatRetro<'_>, texte: String) -> Result<(), String> {
    retro.dire(&texte)
}

#[tauri::command]
fn retro_choisir_port(retro: EtatRetro<'_>, port: u8) -> Result<(), String> {
    retro.choisir_port(port)
}

#[tauri::command]
fn retro_exclure(retro: EtatRetro<'_>, pseudo: String) -> Result<(), String> {
    retro.exclure(&pseudo)
}

#[tauri::command]
fn retro_reserver(retro: EtatRetro<'_>, pseudo: String) -> Result<(), String> {
    retro.reserver(&pseudo)
}

#[tauri::command]
fn retro_croises(retro: EtatRetro<'_>) -> Vec<squad_retro::avatar::Croise> {
    retro.croises()
}

#[tauri::command]
fn retro_choisir_canal(retro: EtatRetro<'_>, canal: squad_retro::versions::Canal) {
    retro.choisir_canal(canal)
}

/// Scanne le dossier des jeux rétro : une fiche par jeu.
#[tauri::command]
async fn retro_bibliotheque(app: AppHandle) -> Result<Vec<retro::FicheVisible>, String> {
    let retro = app.state::<std::sync::Arc<retro::Retro>>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || retro.scanner())
        .await
        .map_err(|_| "Le scan a planté.".to_string())?
}

#[tauri::command]
fn retro_rechercher(retro: EtatRetro<'_>, texte: String) -> Vec<retro::FicheVisible> {
    retro.rechercher(&texte)
}

#[tauri::command]
fn retro_hasard(retro: EtatRetro<'_>, joueurs: Option<u8>, console: Option<squad_retro::Console>) -> Option<retro::FicheVisible> {
    retro.au_hasard(joueurs.unwrap_or(1), console)
}

#[tauri::command]
fn retro_reprendre(retro: EtatRetro<'_>) -> Vec<squad_retro::historique::Partie> {
    retro.reprendre()
}

#[tauri::command]
fn retro_doublons(retro: EtatRetro<'_>) -> Vec<Vec<String>> {
    retro.doublons()
}

/// Lance une version d'un jeu trouvée par le dernier scan.
#[tauri::command]
fn retro_lancer(app: AppHandle, retro: EtatRetro<'_>, chemin: String) -> Result<(), String> {
    retro.lancer(&chemin, None, Some(app))
}

/// Installe ou met à jour les émulateurs à la version validée.
#[tauri::command]
async fn retro_installer(app: AppHandle) -> Result<Vec<String>, String> {
    let retro = app.state::<std::sync::Arc<retro::Retro>>().inner().clone();
    let r = retro.clone().installer_tout(app).await;
    if let Err(e) = &r {
        retro.noter_erreur(e);
    }
    r
}

#[tauri::command]
fn retro_retour_arriere(retro: EtatRetro<'_>, nom: String) -> Result<String, String> {
    retro.retour_arriere(&nom)
}

#[tauri::command]
fn retro_integrite(retro: EtatRetro<'_>) -> std::collections::BTreeMap<String, Vec<String>> {
    retro.integrite()
}

/// L'assistant de première configuration d'une console.
#[tauri::command]
fn retro_assistant(retro: EtatRetro<'_>, console: squad_retro::Console) -> retro::Assistant {
    retro::assistant(&retro, console)
}

#[tauri::command]
fn retro_enregistrer_profil(retro: EtatRetro<'_>, profil: squad_retro::Profil) -> Result<(), String> {
    retro.enregistrer_profil(profil)
}

#[tauri::command]
fn retro_partie_test(retro: EtatRetro<'_>, console: squad_retro::Console) -> Result<String, String> {
    retro.partie_test(console)
}

#[tauri::command]
fn retro_arreter_partie_test(retro: EtatRetro<'_>) {
    retro.arreter_partie_test()
}

#[tauri::command]
fn retro_mods(retro: EtatRetro<'_>, chemin: String) -> Result<Vec<squad_retro::mods::ModRetro>, String> {
    retro.mods_pour(&chemin)
}

#[tauri::command]
async fn retro_installer_mod(app: AppHandle, id: String, chemin: String) -> Result<String, String> {
    let retro = app.state::<std::sync::Arc<retro::Retro>>().inner().clone();
    retro.installer_mod(id, chemin).await
}

#[tauri::command]
fn retro_mods_a_jour(retro: EtatRetro<'_>) -> Vec<squad_retro::mods::ModRetro> {
    retro.mods_a_jour()
}

#[tauri::command]
fn retro_mod_retour_arriere(retro: EtatRetro<'_>, id: String) -> Result<String, String> {
    retro.mod_retour_arriere(&id)
}

#[tauri::command]
fn retro_diagnostic(app: AppHandle, retro: EtatRetro<'_>) -> String {
    retro.diagnostic(&app.package_info().version.to_string())
}

/// Exporte tout (sauf les émulateurs) dans un fichier choisi.
#[tauri::command]
async fn retro_exporter(app: AppHandle) -> Result<Option<String>, String> {
    let Some(fichier) = app
        .dialog()
        .file()
        .set_title("Enregistrer la sauvegarde SQUAD//RETRO")
        .set_file_name("squad-retro-sauvegarde.zip")
        .add_filter("Sauvegarde", &["zip"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let chemin = fichier.into_path().map_err(|e| e.to_string())?;
    app.state::<std::sync::Arc<retro::Retro>>().exporter(&chemin)?;
    Ok(Some(chemin.to_string_lossy().into_owned()))
}

#[tauri::command]
async fn retro_restaurer(app: AppHandle) -> Result<Option<usize>, String> {
    let Some(fichier) = app
        .dialog()
        .file()
        .set_title("Restaurer une sauvegarde SQUAD//RETRO")
        .add_filter("Sauvegarde", &["zip"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let chemin = fichier.into_path().map_err(|e| e.to_string())?;
    app.state::<std::sync::Arc<retro::Retro>>().restaurer(&chemin).map(Some)
}

#[tauri::command]
async fn retro_convertir(app: AppHandle, chemin: String) -> Result<String, String> {
    let retro = app.state::<std::sync::Arc<retro::Retro>>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || retro.convertir(&chemin))
        .await
        .map_err(|_| "La compression a planté.".to_string())?
}

/// Ouvre le dossier des BIOS dans l'explorateur.
#[tauri::command]
fn retro_ouvrir_bios(retro: EtatRetro<'_>) -> Result<(), String> {
    let dossier = retro.etat().dossier_bios;
    let _ = std::fs::create_dir_all(&dossier);
    tauri_plugin_opener::open_path(&dossier, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn retro_heberger(
    app: AppHandle,
    retro: EtatRetro<'_>,
    chemin: String,
    max: Option<usize>,
    mot_de_passe: Option<String>,
    adresse: String,
) -> Result<String, String> {
    retro.heberger(app, &chemin, max.unwrap_or(4), mot_de_passe.filter(|m| !m.is_empty()), adresse)
}

#[tauri::command]
fn retro_rejoindre(app: AppHandle, retro: EtatRetro<'_>, lien: String, chemin: String, mot_de_passe: Option<String>, spectateur: Option<bool>) -> Result<(), String> {
    retro.rejoindre(app, &lien, &chemin, mot_de_passe.filter(|m| !m.is_empty()), spectateur.unwrap_or(false))
}

/// Lit un lien d'invitation (pour savoir quel jeu choisir avant de rejoindre).
#[tauri::command]
fn retro_lire_invitation(lien: String) -> Result<squad_retro::netplay::Invitation, String> {
    squad_retro::netplay::Invitation::lire_partout(&lien)
}

#[tauri::command]
fn retro_pret(retro: EtatRetro<'_>) -> Result<(), String> {
    retro.pret()
}

#[tauri::command]
fn retro_lancer_room(retro: EtatRetro<'_>) -> Result<u64, String> {
    retro.lancer_room()
}

#[tauri::command]
fn retro_quitter_room(retro: EtatRetro<'_>) {
    retro.quitter_room()
}

/// Le ping vers un hôte, et ce qu'il vaut pour jouer.
#[tauri::command]
async fn retro_ping(adresse: String, port: Option<u16>) -> Result<(u128, String), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = squad_retro::netplay::mesurer_ping(
            &adresse,
            port.unwrap_or(squad_retro::room_reseau::PORT_ROOM),
            Duration::from_secs(3),
        )?;
        Ok((p.as_millis(), squad_retro::netplay::qualite(p).to_string()))
    })
    .await
    .map_err(|_| "Le test a planté.".to_string())?
}

/// La fenêtre SQUAD//RETRO : une page locale de l'app (dist/retro.html),
/// qui marche aussi sans compte SQUAD — la base de l'app publique.
const RETRO: &str = "retro";

/// Où l'app range ses données. En mode portable (un fichier `portable.txt`
/// à côté de l'exécutable, pour une clé USB), tout va dans le dossier
/// `SQUAD-donnees` à côté de lui ; sinon dans le dossier habituel de Windows.
fn dossier_donnees(app: &AppHandle) -> Option<std::path::PathBuf> {
    let a_cote = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf()));
    if let Some(d) = a_cote.filter(|d| d.join("portable.txt").is_file()) {
        return Some(d.join("SQUAD-donnees"));
    }
    app.path().app_data_dir().ok()
}

fn ouvrir_retro(app: &AppHandle) -> tauri::Result<()> {
    if let Some(fenetre) = app.get_webview_window(RETRO) {
        let _ = fenetre.show();
        let _ = fenetre.set_focus();
        return Ok(());
    }
    WebviewWindowBuilder::new(app, RETRO, WebviewUrl::App("retro.html".into()))
        .title("SQUAD//RETRO")
        .inner_size(1100.0, 720.0)
        .min_inner_size(760.0, 480.0)
        .center()
        .build()?;
    Ok(())
}

/// La boucle qui regarde quels jeux tournent, dans son propre fil pour ne
/// jamais bloquer la fenêtre.
fn demarrer_la_surveillance(app: &AppHandle) {
    let fichier = dossier_donnees(app).map(|d| d.join("parties.json"));
    app.manage(parties::Parties::charger(fichier));

    let app = app.clone();
    std::thread::spawn(move || {
        let mut systeme = sysinfo::System::new();
        let mut dossiers: Vec<(u32, String, String)> = Vec::new();
        let mut tour: u32 = 0;
        loop {
            if tour % RELIRE_LES_JEUX_TOUS_LES == 0 {
                dossiers = steam::jeux_et_dossiers()
                    .into_iter()
                    .map(|(jeu, dossier)| (jeu.appid, jeu.title, parties::normaliser(&dossier)))
                    .collect();
            }
            tour = tour.wrapping_add(1);

            let programmes = parties::programmes(&mut systeme);

            // Le client LoL : le compagnon s'ouvre avec lui et se ferme avec lui.
            let suivi = app.state::<lol::Lol>();
            let avant = suivi.acces().is_some();
            let acces = lol::acces_client(&programmes);
            let maintenant = acces.is_some();
            suivi.noter(acces);
            if maintenant && !avant && app.state::<reglages::Reglages>().compagnon_auto() {
                let _ = creer_le_compagnon(&app);
            } else if !maintenant && avant && !SEUL {
                // Seul, le compagnon EST l'app : il reste ouvert.
                if let Some(fenetre) = app.get_webview_window(COMPAGNON) {
                    let _ = fenetre.close();
                }
            }

            let mut vus = parties::reconnaitre(&programmes, &dossiers);
            vus.extend(hors_steam::reconnaitre(
                &app.state::<hors_steam::HorsSteam>().liens(),
                &programmes,
            ));
            let carnet = app.state::<parties::Parties>();
            let avant: Vec<String> = carnet.en_cours().into_iter().map(|p| p.id).collect();
            if carnet.relever(&vus, parties::maintenant_ms()) {
                // Le site écoute cet événement pour envoyer tout de suite ;
                // s'il ne l'entend pas, il repasse de lui-même chaque minute.
                let _ = app.emit("parties", ());
            }
            let apres: Vec<String> = carnet.en_cours().into_iter().map(|p| p.id).collect();
            if avant != apres {
                // Un jeu vient d'être lancé ou fermé : le site met à jour
                // « en jeu » pour la bande sans attendre.
                let _ = app.emit("en-cours", ());
            }
            std::thread::sleep(INTERVALLE);
        }
    });
}

/// Cherche une nouvelle version et l'installe sans rien demander. L'app se
/// ferme le temps de l'installation puis repart, d'où une règle : jamais
/// pendant qu'un jeu tourne, pour ne pas couper une partie en deux.
fn demarrer_les_mises_a_jour(app: &AppHandle) {
    // En développement (npm run dev), la version locale n'a pas de sens face
    // aux versions publiées : on ne cherche rien.
    if cfg!(debug_assertions) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(PREMIERE_RECHERCHE);
        loop {
            let un_jeu_tourne = !app.state::<parties::Parties>().en_cours().is_empty();
            let mut joint = true;
            if !un_jeu_tourne {
                tauri::async_runtime::block_on(async {
                    let Ok(updater) = app.updater() else { return };
                    match updater.check().await {
                        Ok(Some(mise_a_jour)) => {
                            let _ = mise_a_jour.download_and_install(|_, _| {}, || {}).await;
                        }
                        Ok(None) => {}
                        // Au démarrage de Windows, le réseau n'est pas
                        // toujours prêt : on réessaie bientôt, pas dans une heure.
                        Err(_) => joint = false,
                    }
                });
            }
            std::thread::sleep(if joint { ENTRE_DEUX_RECHERCHES } else { NOUVEL_ESSAI });
        }
    });
}

/// Une petite fenêtre de message, sans bloquer l'app.
fn prevenir(app: &AppHandle, texte: String) {
    app.dialog().message(texte).title(NOM).show(|_| {});
}

/// « Vérifier les mises à jour », depuis le menu de l'icône : la même
/// recherche que la vérification automatique, mais tout de suite, et avec
/// une réponse dans les deux cas. L'installeur ferme l'app puis la relance.
fn verifier_maintenant(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let updater = match app.updater() {
            Ok(updater) => updater,
            Err(e) => return prevenir(&app, format!("Impossible de chercher une mise à jour : {e}")),
        };
        let trouvee = match tauri::async_runtime::block_on(updater.check()) {
            Ok(trouvee) => trouvee,
            Err(e) => return prevenir(&app, format!("Impossible de chercher une mise à jour : {e}")),
        };
        let Some(mise_a_jour) = trouvee else {
            return prevenir(&app, format!("{NOM} est à jour (version {}).", app.package_info().version));
        };
        prevenir(
            &app,
            format!("Version {} trouvée : installation, {NOM} va redémarrer.", mise_a_jour.version),
        );
        if let Err(e) = tauri::async_runtime::block_on(mise_a_jour.download_and_install(|_, _| {}, || {})) {
            prevenir(&app, format!("La mise à jour a échoué : {e}"));
        }
    });
}

/// L'étiquette de la fenêtre du compagnon LoL.
const COMPAGNON: &str = "compagnon";
const OVERLAY: &str = "overlay";

/// L'overlay en jeu : une fenêtre transparente, toujours devant, que la
/// souris traverse, posée sur tout l'écran principal. Elle affiche la page
/// /compagnon/lol/overlay du site (ce que le tableau des scores montre déjà,
/// les objectifs publics, ton matchup). Le jeu doit être en « plein écran
/// fenêtré » (le plein écran exclusif passe devant toute fenêtre).
fn ouvrir_l_overlay(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window(OVERLAY).is_some() {
        return Ok(());
    }
    let url = Url::parse(&format!("https://{}/compagnon/lol/overlay", liens::SITE)).expect("adresse de l'overlay");
    let mut fenetre = WebviewWindowBuilder::new(app, OVERLAY, WebviewUrl::External(url))
        .title("SQUAD Overlay")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .on_navigation(reste_dans_la_fenetre);
    if let Ok(Some(ecran)) = app.primary_monitor() {
        let taille = ecran.size().to_logical::<f64>(ecran.scale_factor());
        fenetre = fenetre.inner_size(taille.width, taille.height).position(0.0, 0.0);
    }
    let fenetre = fenetre.build()?;
    // Les clics passent au jeu : l'overlay ne se touche pas.
    let _ = fenetre.set_ignore_cursor_events(true);
    Ok(())
}

/// L'overlay Street Fighter 6 : les BnB du perso choisi (dans PLAY), dans
/// une colonne transparente à droite de l'écran, toujours devant, que la
/// souris traverse. Il s'ouvre et se ferme avec Ctrl+Maj+F6, en jeu comme
/// ailleurs (le jeu doit être en « plein écran fenêtré »).
const OVERLAY_SF6: &str = "overlay_sf6";
const RACCOURCI_SF6: &str = "ctrl+shift+F6";

fn ouvrir_l_overlay_sf6(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window(OVERLAY_SF6).is_some() {
        return Ok(());
    }
    let url = Url::parse(&format!("https://{}/compagnon/sf6/overlay", liens::SITE)).expect("adresse de l'overlay SF6");
    let mut fenetre = WebviewWindowBuilder::new(app, OVERLAY_SF6, WebviewUrl::External(url))
        .title("SQUAD Overlay SF6")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .on_navigation(reste_dans_la_fenetre);
    if let Ok(Some(ecran)) = app.primary_monitor() {
        let taille = ecran.size().to_logical::<f64>(ecran.scale_factor());
        let largeur = 440.0_f64.min(taille.width);
        let hauteur = (taille.height * 0.8).max(320.0).min(taille.height);
        fenetre = fenetre
            .inner_size(largeur, hauteur)
            .position((taille.width - largeur - 16.0).max(0.0), (taille.height - hauteur) / 2.0);
    }
    let fenetre = fenetre.build()?;
    let _ = fenetre.set_ignore_cursor_events(true);
    Ok(())
}

/// Ouvre l'overlay SF6 s'il est fermé, le ferme s'il est ouvert.
fn basculer_l_overlay_sf6(app: &AppHandle) {
    if let Some(fenetre) = app.get_webview_window(OVERLAY_SF6) {
        let _ = fenetre.close();
    } else {
        let _ = ouvrir_l_overlay_sf6(app);
    }
}

/// La notification « On lance » : une petite fenêtre en bas à droite de
/// l'écran (« Jerem lance Lethal Company — Rejoindre »), quand un pote lance
/// un jeu depuis PLAY et que SQUAD n'est pas au premier plan. Une fenêtre à
/// nous plutôt qu'un toast Windows : son bouton Rejoindre ramène l'app sur
/// le bon jeu, ce qu'un toast d'une app non empaquetée ne sait pas faire.
const TOAST: &str = "toast";
static TOAST_NUMERO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Un identifiant de la base (uuid), et rien d'autre.
fn est_un_uuid(id: &str) -> bool {
    id.len() == 36
        && id
            .char_indices()
            .all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

fn fermer_le_toast(app: &AppHandle) {
    if let Some(fenetre) = app.get_webview_window(TOAST) {
        let _ = fenetre.close();
    }
}

/// Montre la notification d'un lancement. Rend faux quand SQUAD est déjà
/// au premier plan (le bandeau du site suffit alors).
#[tauri::command]
async fn notifier_lancement(
    app: AppHandle,
    id: String,
    qui: String,
    jeu: String,
    game_id: String,
) -> Result<bool, String> {
    if !est_un_uuid(&id) || !est_un_uuid(&game_id) {
        return Err("Lancement inconnu.".into());
    }
    if let Some(principale) = app.get_webview_window("main") {
        let devant = principale.is_visible().unwrap_or(false)
            && !principale.is_minimized().unwrap_or(false)
            && principale.is_focused().unwrap_or(false);
        if devant {
            return Ok(false);
        }
    }
    fermer_le_toast(&app);
    let mut url = Url::parse(&format!("https://{}/notification", liens::SITE)).expect("adresse de la notification");
    url.query_pairs_mut()
        .append_pair("id", &id)
        .append_pair("qui", &qui.chars().take(40).collect::<String>())
        .append_pair("jeu", &jeu.chars().take(80).collect::<String>())
        .append_pair("game", &game_id);
    let mut fenetre = WebviewWindowBuilder::new(&app, TOAST, WebviewUrl::External(url))
        .title("SQUAD")
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .inner_size(380.0, 112.0)
        .on_navigation(reste_dans_la_fenetre);
    if let Ok(Some(ecran)) = app.primary_monitor() {
        let taille = ecran.size().to_logical::<f64>(ecran.scale_factor());
        // Au-dessus de la barre des tâches, dans le coin.
        fenetre = fenetre.position((taille.width - 396.0).max(0.0), (taille.height - 172.0).max(0.0));
    }
    fenetre.build().map_err(|e| e.to_string())?;
    // Elle s'en va seule au bout de vingt secondes (sauf si une autre l'a remplacée).
    let numero = TOAST_NUMERO.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(20));
        if TOAST_NUMERO.load(std::sync::atomic::Ordering::SeqCst) == numero {
            fermer_le_toast(&app2);
        }
    });
    Ok(true)
}

/// « Rejoindre » sur la notification : SQUAD revient devant, sur le jeu dans PLAY.
#[tauri::command]
async fn toast_rejoindre(app: AppHandle, game_id: String) -> Result<(), String> {
    if !est_un_uuid(&game_id) {
        return Err("Jeu inconnu.".into());
    }
    fermer_le_toast(&app);
    let url = Url::parse(&format!("https://{}/play?jeu={game_id}", liens::SITE)).map_err(|e| e.to_string())?;
    if let Some(principale) = app.get_webview_window("main") {
        let _ = principale.navigate(url);
    }
    montrer(&app);
    Ok(())
}

/// « Fermer » sur la notification.
#[tauri::command]
async fn toast_fermer(app: AppHandle) {
    fermer_le_toast(&app);
}

/// L'overlay SF6 demandé par PLAY : `afficher` absent, il bascule.
#[tauri::command]
async fn sf6_overlay(app: AppHandle, afficher: Option<bool>) -> Result<bool, String> {
    match afficher {
        Some(true) => ouvrir_l_overlay_sf6(&app).map_err(|e| e.to_string())?,
        Some(false) => {
            if let Some(fenetre) = app.get_webview_window(OVERLAY_SF6) {
                let _ = fenetre.close();
            }
        }
        None => basculer_l_overlay_sf6(&app),
    }
    Ok(app.get_webview_window(OVERLAY_SF6).is_some())
}

/// Montre ou retire l'overlay en jeu (demandé par la page du compagnon).
#[tauri::command]
async fn lol_overlay(app: AppHandle, afficher: bool) -> Result<(), String> {
    if afficher {
        ouvrir_l_overlay(&app).map_err(|e| e.to_string())
    } else {
        if let Some(fenetre) = app.get_webview_window(OVERLAY) {
            let _ = fenetre.close();
        }
        Ok(())
    }
}

/// La fenêtre du compagnon LoL : étroite, à droite de l'écran, à côté du
/// client. Elle affiche la page /compagnon/lol du site, qui lit le client
/// par la commande `lol_etat`.
fn creer_le_compagnon(app: &AppHandle) -> tauri::Result<()> {
    if let Some(fenetre) = app.get_webview_window(COMPAGNON) {
        let _ = fenetre.show();
        let _ = fenetre.unminimize();
        let _ = fenetre.set_focus();
        return Ok(());
    }
    let url = Url::parse(&format!("https://{}/compagnon/lol", liens::SITE)).expect("adresse du compagnon");
    // Une vraie appli (menu à gauche, pages) : grande par défaut, sans
    // dépasser l'écran. Rétrécie, elle passe en colonne d'icônes.
    let ecran = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|e| e.size().to_logical::<f64>(e.scale_factor()));
    let (largeur, hauteur) = match ecran {
        Some(t) => ((t.width - 32.0).clamp(420.0, 1240.0), (t.height - 80.0).clamp(480.0, 820.0)),
        None => (1240.0, 820.0),
    };
    let mut fenetre = WebviewWindowBuilder::new(app, COMPAGNON, WebviewUrl::External(url))
        .title("SQUAD Compagnon")
        .inner_size(largeur, hauteur)
        .min_inner_size(400.0, 480.0)
        .on_navigation(|url| {
            if reste_dans_la_fenetre(url) {
                true
            } else {
                ouvrir_dans_le_navigateur(url);
                false
            }
        })
        .on_new_window(|url, _| {
            ouvrir_dans_le_navigateur(&url);
            NewWindowResponse::Deny
        });
    if let Some(t) = ecran {
        fenetre = fenetre.position((t.width - largeur - 16.0).max(0.0), 40.0);
    }
    fenetre.build()?;
    Ok(())
}

/// La fenêtre, construite ici plutôt que par la configuration pour pouvoir
/// décider où vont les liens. Cachée quand Windows lance l'app au démarrage.
fn creer_la_fenetre(app: &AppHandle, visible: bool) -> tauri::Result<()> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .cloned()
        .expect("la fenêtre « main » manque dans tauri.conf.json");

    WebviewWindowBuilder::from_config(app, &config)?
        .visible(visible)
        // Une page qui remplace celle de la fenêtre (lien normal) : hors du
        // site et de la connexion, elle part dans le navigateur.
        .on_navigation(|url| {
            if reste_dans_la_fenetre(url) {
                true
            } else {
                ouvrir_dans_le_navigateur(url);
                false
            }
        })
        // Un lien « nouvel onglet » : toujours le navigateur, jamais une
        // seconde fenêtre SQUAD sans barre d'adresse.
        .on_new_window(|url, _| {
            ouvrir_dans_le_navigateur(&url);
            NewWindowResponse::Deny
        })
        .build()?;
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        // Une seule instance : un lien squadretro:// cliqué pendant que l'app
        // tourne arrive dans celle-ci (via le plugin deep-link).
        .plugin(tauri_plugin_single_instance::init(|app, _arguments, _dossier| {
            if let Some(f) = app.get_webview_window("main") {
                let _ = f.show();
                let _ = f.set_focus();
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![ARG_DEMARRAGE]),
        ))
        .setup(|app| {
            let lance_par_windows = std::env::args().any(|a| a == ARG_DEMARRAGE);
            let donnees = dossier_donnees(app.handle());
            app.manage(reglages::Reglages::charger(donnees.as_ref().map(|d| d.join("reglages.json"))));
            app.manage(hors_steam::HorsSteam::charger(donnees.as_ref().map(|d| d.join("hors-steam.json"))));
            app.manage(lol::Lol::nouveau());
            app.manage(mods::Mods::charger(donnees.clone()));
            let retro = std::sync::Arc::new(retro::Retro::charger(donnees.clone()));
            app.manage(retro.clone());
            // Le téléphone comme manette et l'overlay OBS.
            app.manage(serveur_local::ServeurLocal::demarrer(retro));
            retro::demarrer_manettes(app.handle());
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                #[cfg(any(windows, target_os = "linux"))]
                let _ = app.deep_link().register_all();
                let h = app.handle().clone();
                app.deep_link().on_open_url(move |e| {
                    for u in e.urls() {
                        let _ = envoyer_invitation(&h, u.as_str());
                    }
                });
                // L'app lancée par un clic sur un lien : il est déjà là.
                if let Ok(Some(liens)) = app.deep_link().get_current() {
                    for u in liens {
                        let _ = envoyer_invitation(app.handle(), u.as_str());
                    }
                }
            }
            if SEUL {
                // Au démarrage de Windows, il attend LoL sans rien ouvrir.
                if !lance_par_windows {
                    creer_le_compagnon(app.handle())?;
                }
            } else {
                creer_la_fenetre(app.handle(), !lance_par_windows)?;
            }

            let ouvrir = MenuItem::with_id(app, "ouvrir", "Ouvrir SQUAD", true, None::<&str>)?;
            let demarrage = CheckMenuItem::with_id(
                app,
                "demarrage",
                "Lancer avec Windows",
                true,
                app.autolaunch().is_enabled().unwrap_or(false),
                None::<&str>,
            )?;
            // Invisible : l'app continue de compter le temps de jeu, mais le
            // site n'annonce plus à la bande à quoi on joue.
            let invisible = CheckMenuItem::with_id(
                app,
                "invisible",
                "Invisible pour la bande",
                true,
                app.state::<reglages::Reglages>().invisible(),
                None::<&str>,
            )?;
            let compagnon = MenuItem::with_id(app, "compagnon", "Ouvrir le compagnon LoL", true, None::<&str>)?;
            let retro = MenuItem::with_id(app, "retro", "SQUAD//RETRO", true, None::<&str>)?;
            let compagnon_auto = CheckMenuItem::with_id(
                app,
                "compagnon_auto",
                "Compagnon LoL avec le jeu",
                true,
                app.state::<reglages::Reglages>().compagnon_auto(),
                None::<&str>,
            )?;
            let separateur = PredefinedMenuItem::separator(app)?;
            // La version installée, grisée : utile pour savoir si la mise à
            // jour est passée quand un pote signale un souci.
            let version = MenuItem::with_id(
                app,
                "version",
                format!("{NOM} {}", app.package_info().version),
                false,
                None::<&str>,
            )?;
            let verifier = MenuItem::with_id(app, "verifier", "Vérifier les mises à jour", true, None::<&str>)?;
            let quitter = MenuItem::with_id(app, "quitter", "Quitter", true, None::<&str>)?;
            // Seul, ni « Ouvrir SQUAD » ni « Invisible » : il n'y a ni site
            // complet ni présence à cacher.
            let menu = if SEUL {
                Menu::with_items(
                    app,
                    &[&compagnon, &demarrage, &compagnon_auto, &separateur, &version, &verifier, &quitter],
                )?
            } else {
                Menu::with_items(
                    app,
                    &[
                        &ouvrir,
                        &compagnon,
                        &retro,
                        &demarrage,
                        &invisible,
                        &compagnon_auto,
                        &separateur,
                        &version,
                        &verifier,
                        &quitter,
                    ],
                )?
            };

            let case_demarrage = demarrage.clone();
            let case_invisible = invisible.clone();
            let case_compagnon = compagnon_auto.clone();
            TrayIconBuilder::with_id("squad")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip(NOM)
                .menu(&menu)
                // Clic gauche = ouvrir, clic droit = le menu : le réflexe
                // habituel des icônes de la barre des tâches sous Windows.
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "ouvrir" => montrer(app),
                    "demarrage" => {
                        // On repart de l'état réel plutôt que de la case :
                        // si Windows refuse, la case doit dire la vérité.
                        let actif = app.autolaunch().is_enabled().unwrap_or(false);
                        let _ = if actif {
                            app.autolaunch().disable()
                        } else {
                            app.autolaunch().enable()
                        };
                        let _ = case_demarrage.set_checked(app.autolaunch().is_enabled().unwrap_or(false));
                    }
                    "invisible" => {
                        let etat = app.state::<reglages::Reglages>().basculer_invisible();
                        let _ = case_invisible.set_checked(etat);
                        let _ = app.emit("invisible", etat);
                    }
                    "verifier" => verifier_maintenant(app),
                    "retro" => {
                        let _ = ouvrir_retro(app);
                    }
                    "compagnon" => {
                        let _ = creer_le_compagnon(app);
                    }
                    "compagnon_auto" => {
                        let etat = app.state::<reglages::Reglages>().basculer_compagnon_auto();
                        let _ = case_compagnon.set_checked(etat);
                    }
                    "quitter" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|icone, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        montrer(icone.app_handle());
                    }
                })
                .build(app)?;

            demarrer_la_surveillance(app.handle());
            demarrer_les_mises_a_jour(app.handle());
            // Ctrl+Maj+F6 : l'overlay Street Fighter 6, partout. Si un autre
            // programme a déjà pris ce raccourci, l'app démarre quand même
            // (le bouton de PLAY reste là).
            // Ctrl+Alt+C : le clip des 30 dernières secondes, en jeu.
            let _ = app.global_shortcut().on_shortcut("ctrl+alt+C", |app, _raccourci, evenement| {
                if evenement.state == ShortcutState::Pressed {
                    retro_commandes::faire_clip(app);
                }
            });
            // Ctrl+Alt+R : SQUAD//RETRO, partout.
            let _ = app.global_shortcut().on_shortcut("ctrl+alt+R", |app, _raccourci, evenement| {
                if evenement.state == ShortcutState::Pressed {
                    let _ = ouvrir_retro(app);
                }
            });
            let _ = app.global_shortcut().on_shortcut(RACCOURCI_SF6, |app, _raccourci, evenement| {
                if evenement.state == ShortcutState::Pressed {
                    basculer_l_overlay_sf6(app);
                }
            });
            Ok(())
        })
        // Fermer la fenêtre la cache au lieu de quitter : l'app doit rester
        // en vie pour voir les jeux lancés. On quitte vraiment depuis le
        // menu de l'icône.
        .on_window_event(|fenetre, event| {
            // Seule la fenêtre principale se cache au lieu de fermer : le
            // compagnon, lui, se ferme pour de bon — sauf quand il est
            // l'app à lui tout seul.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if fenetre.label() == "main" || (SEUL && fenetre.label() == COMPAGNON) {
                    let _ = fenetre.hide();
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            jeux_installes,
            parties_a_envoyer,
            parties_envoyees,
            parties_en_cours,
            presence_invisible,
            jeux_hors_steam,
            choisir_programme,
            associer_jeu_hors_steam,
            retirer_jeu_hors_steam,
            lancer_jeu_hors_steam,
            lol_etat,
            ouvrir_compagnon,
            lol_importer_runes,
            lol_importer_sorts,
            lol_importer_objets,
            lol_overlay,
            sf6_overlay,
            notifier_lancement,
            toast_rejoindre,
            toast_fermer,
            serveur_allumer,
            mod_installer,
            mod_desinstaller,
            mods_installes,
            retro_etat,
            retro_choisir_dossier,
            retro_choisir_retroarch,
            retro_choisir_pseudo,
            retro_choisir_canal,
            retro_bibliotheque,
            retro_rechercher,
            retro_hasard,
            retro_reprendre,
            retro_doublons,
            retro_lancer,
            retro_installer,
            retro_retour_arriere,
            retro_integrite,
            retro_assistant,
            retro_enregistrer_profil,
            retro_partie_test,
            retro_arreter_partie_test,
            retro_mods,
            retro_installer_mod,
            retro_mods_a_jour,
            retro_mod_retour_arriere,
            retro_diagnostic,
            retro_exporter,
            retro_restaurer,
            retro_convertir,
            retro_ouvrir_bios,
            retro_heberger,
            retro_rejoindre,
            retro_lire_invitation,
            retro_pret,
            retro_lancer_room,
            retro_quitter_room,
            retro_ping,
            retro_enregistrer_compte,
            retro_supprimer_compte,
            retro_choisir_compte,
            retro_choisir_theme,
            retro_croises,
            retro_ra_classement_reglages,
            retro_ra_classement,
            retro_connexion_ra,
            retro_reglage_ra,
            retro_choisir_synchro,
            retro_synchroniser,
            retro_ouvrir_lien,
            retro_parties_a_envoyer,
            retro_parties_envoyees,
            retro_room_publique,
            retro_squad,
            retro_ouvrir_invitation,
            retro_commandes::retro_reglages_public,
            retro_commandes::retro_activer_optionnel,
            retro_commandes::retro_ranger,
            retro_commandes::retro_ranger_comme,
            retro_commandes::retro_choisir_a_ranger,
            retro_commandes::retro_verifier_dump,
            retro_commandes::retro_guide_dump,
            retro_commandes::retro_chercher_imports,
            retro_commandes::retro_chercher_import_dans,
            retro_commandes::retro_importer,
            retro_commandes::retro_retirer_dossier,
            retro_commandes::retro_importer_sauvegarde_console,
            retro_commandes::retro_verifier_invitation,
            retro_commandes::retro_carnet,
            retro_commandes::retro_ecrire_carnet,
            retro_commandes::retro_reglages_communaute,
            retro_commandes::retro_proposer_reglages,
            retro_commandes::retro_manette_communaute,
            retro_commandes::retro_proposer_manette,
            retro_commandes::retro_clip,
            retro_commandes::retro_ouvrir_clips,
            retro_commandes::retro_diffusion_hote,
            retro_commandes::retro_diffusion_arreter,
            retro_commandes::retro_diffusion_accepter,
            retro_commandes::retro_diffusion_appairer,
            retro_commandes::retro_diffusion_recevoir,
            retro_commandes::retro_batteries,
            retro_commandes::retro_entrer_invite,
            retro_commandes::retro_sortir_invite,
            retro_commandes::retro_serveur_local,
            retro_commandes::retro_plein_ecran,
            retro_commandes::retro_ouvrir_dossier_jeux,
            retro_commandes::retro_cles_switch,
            retro_commandes::retro_etat_switch,
            retro_commandes::retro_ouvrir_nextendo,
            retro_squad_en_ligne,
            retro_enregistrer_fiche,
            retro_options_mod,
            retro_avant_lancement,
            retro_stats,
            retro_dire,
            retro_choisir_port,
            retro_exclure,
            retro_reserver
        ])
        .run(tauri::generate_context!())
        .expect("l'app n'a pas pu démarrer");
}

#[cfg(test)]
mod tests_notification {
    use super::est_un_uuid;

    #[test]
    fn uuid_seulement() {
        assert!(est_un_uuid("123e4567-e89b-12d3-a456-426614174000"));
        assert!(!est_un_uuid("123e4567-e89b-12d3-a456-42661417400"));
        assert!(!est_un_uuid("../../play?jeu=x&autre=yyyyyyyyyyyyyyy"));
        assert!(!est_un_uuid("123e4567ae89b-12d3-a456-426614174000"));
    }
}
