//! Les commandes de la fenêtre SQUAD//RETRO pour la version publique
//! (voir `retro::public` et `serveur_local`).

use crate::retro::{self, public};
use crate::serveur_local::{InfosServeur, ServeurLocal};
use squad_retro::import::{RegionCarte, Source, Trouvaille};
use squad_retro::{carnet, communaute, dump, Console};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

type EtatRetro<'a> = tauri::State<'a, Arc<retro::Retro>>;

fn retro_de(app: &AppHandle) -> Arc<retro::Retro> {
    app.state::<Arc<retro::Retro>>().inner().clone()
}

#[tauri::command]
pub fn retro_reglages_public(retro: EtatRetro<'_>, reglages: public::ReglagesPublic) -> Result<(), String> {
    retro.reglages_public(reglages)
}

#[tauri::command]
pub fn retro_activer_optionnel(retro: EtatRetro<'_>, nom: String) -> Result<(), String> {
    retro.activer_optionnel(&nom)
}

// ----- Rangement, dumps -----

#[tauri::command]
pub fn retro_ranger(retro: EtatRetro<'_>, chemins: Vec<String>) -> Result<Vec<public::Rangement>, String> {
    retro.ranger(chemins)
}

#[tauri::command]
pub fn retro_ranger_comme(retro: EtatRetro<'_>, chemin: String, console: Console) -> Result<String, String> {
    retro.ranger_comme(&chemin, console)
}

/// Choisir des fichiers de jeux à ranger (en plus du glisser-déposer).
#[tauri::command]
pub async fn retro_choisir_a_ranger(app: AppHandle) -> Result<Vec<public::Rangement>, String> {
    let Some(fichiers) = app.dialog().file().set_title("Les jeux à ranger").blocking_pick_files() else {
        return Ok(Vec::new());
    };
    let chemins = fichiers.into_iter().filter_map(|f| f.into_path().ok()).map(|p| p.to_string_lossy().into_owned()).collect();
    retro_de(&app).ranger(chemins)
}

#[tauri::command]
pub async fn retro_verifier_dump(app: AppHandle, console: Option<Console>) -> Result<Option<(String, public::VerifDump)>, String> {
    let Some(f) = app.dialog().file().set_title("Le fichier à vérifier").blocking_pick_file() else {
        return Ok(None);
    };
    let chemin = f.into_path().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
    let retro = retro_de(&app);
    let c = chemin.clone();
    let v = tauri::async_runtime::spawn_blocking(move || retro.verifier_dump(&c, console)).await.map_err(|e| e.to_string())?;
    Ok(Some((chemin, v)))
}

#[tauri::command]
pub fn retro_guide_dump(console: Console) -> Vec<dump::Etape> {
    dump::guide(console)
}

// ----- Import -----

#[tauri::command]
pub async fn retro_chercher_imports(app: AppHandle) -> Vec<Trouvaille> {
    let retro = retro_de(&app);
    tauri::async_runtime::spawn_blocking(move || retro.chercher_imports()).await.unwrap_or_default()
}

#[tauri::command]
pub async fn retro_chercher_import_dans(app: AppHandle) -> Result<Option<Trouvaille>, String> {
    let Some(d) = app.dialog().file().set_title("Le dossier de ton ancien émulateur").blocking_pick_folder() else {
        return Ok(None);
    };
    let d = d.into_path().map_err(|e| e.to_string())?;
    retro_de(&app).chercher_import_dans(&d.to_string_lossy()).map(Some)
}

#[tauri::command]
pub async fn retro_importer(app: AppHandle, source: Source, racine: String) -> Result<public::BilanImport, String> {
    let retro = retro_de(&app);
    tauri::async_runtime::spawn_blocking(move || retro.importer(source, &racine)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn retro_retirer_dossier(retro: EtatRetro<'_>, chemin: String) {
    retro.retirer_dossier(&chemin)
}

/// Une sauvegarde d'une vraie console : un fichier (.raw, .gci) ou un
/// dossier (sauvegarde Wii extraite).
#[tauri::command]
pub async fn retro_importer_sauvegarde_console(app: AppHandle, dossier: bool, region: RegionCarte) -> Result<Option<String>, String> {
    let choix = if dossier {
        app.dialog().file().set_title("Le dossier de la sauvegarde Wii (4 lettres, ex. RMGP)").blocking_pick_folder()
    } else {
        app.dialog().file().set_title("La carte mémoire (.raw) ou la sauvegarde (.gci)").blocking_pick_file()
    };
    let Some(c) = choix else { return Ok(None) };
    let chemin = c.into_path().map_err(|e| e.to_string())?;
    retro_de(&app).importer_sauvegarde_console(&chemin.to_string_lossy(), region).map(Some)
}

// ----- Invitation, carnet -----

#[tauri::command]
pub async fn retro_verifier_invitation(app: AppHandle, lien: String) -> Result<public::VerifInvitation, String> {
    let retro = retro_de(&app);
    tauri::async_runtime::spawn_blocking(move || retro.verifier_invitation(&lien)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn retro_carnet(retro: EtatRetro<'_>, titre: String) -> Vec<carnet::Note> {
    retro.carnet(&titre)
}

#[tauri::command]
pub fn retro_ecrire_carnet(retro: EtatRetro<'_>, titre: String, texte: String) -> Result<Vec<carnet::Note>, String> {
    retro.ecrire_carnet(&titre, &texte)
}

// ----- Communauté -----

#[tauri::command]
pub async fn retro_reglages_communaute(app: AppHandle, console: Console, titre: String) -> Result<communaute::ReglagesPartages, String> {
    retro_de(&app).reglages_communaute(console, &titre).await
}

fn ouvrir_proposition(app: &AppHandle, url: &str) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    if !url.starts_with("https://github.com/Reskell/Squad-retro/new/main/communaute/") {
        return Err("Adresse refusée.".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn retro_proposer_reglages(app: AppHandle, console: Console, titre: String, note: String) -> Result<(), String> {
    let url = retro_de(&app).proposer_reglages(console, &titre, &note)?;
    ouvrir_proposition(&app, &url)
}

#[tauri::command]
pub async fn retro_manette_communaute(app: AppHandle, console: Console) -> Result<String, String> {
    retro_de(&app).manette_communaute(console).await
}

#[tauri::command]
pub fn retro_proposer_manette(app: AppHandle, console: Console) -> Result<(), String> {
    let url = retro_de(&app).proposer_manette(console)?;
    ouvrir_proposition(&app, &url)
}

// ----- Clips -----

/// Le clip des 30 dernières secondes (aussi sur Ctrl+Alt+C).
pub fn faire_clip(app: &AppHandle) {
    let retro = retro_de(app);
    let app = app.clone();
    std::thread::spawn(move || {
        let r = retro.clip();
        let _ = app.emit("retro-clip", serde_json::json!({ "ok": r.is_ok(), "texte": r.unwrap_or_else(|e| e) }));
    });
}

#[tauri::command]
pub fn retro_clip(app: AppHandle) {
    faire_clip(&app)
}

#[tauri::command]
pub fn retro_ouvrir_clips(retro: EtatRetro<'_>) -> Result<(), String> {
    let d = retro.dossier_clips();
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    tauri_plugin_opener::open_path(&d, None::<&str>).map_err(|e| e.to_string())
}

// ----- Coop à distance -----

#[tauri::command]
pub fn retro_diffusion_hote(retro: EtatRetro<'_>) -> Result<String, String> {
    retro.diffusion_hote()
}

#[tauri::command]
pub fn retro_diffusion_arreter(retro: EtatRetro<'_>) {
    retro.arreter_diffusion()
}

#[tauri::command]
pub async fn retro_diffusion_accepter(app: AppHandle, code: String, nom: String) -> Result<(), String> {
    retro_de(&app).diffusion_accepter(code, nom).await
}

#[tauri::command]
pub fn retro_diffusion_appairer(retro: EtatRetro<'_>, hote: String) -> Result<String, String> {
    retro.diffusion_appairer(&hote)
}

#[tauri::command]
pub fn retro_diffusion_recevoir(retro: EtatRetro<'_>, hote: String) -> Result<(), String> {
    retro.diffusion_recevoir(&hote)
}

/// Ouvre le dossier des jeux (d'une console, ou tout entier) dans l'explorateur.
#[tauri::command]
pub fn retro_ouvrir_dossier_jeux(retro: EtatRetro<'_>, console: Option<Console>) -> Result<(), String> {
    let d = retro.dossier_jeux_de(console)?;
    tauri_plugin_opener::open_path(&d, None::<&str>).map_err(|e| e.to_string())
}

// ----- Switch -----

#[tauri::command]
pub async fn retro_cles_switch(app: AppHandle) -> Result<bool, String> {
    let Some(f) = app.dialog().file().set_title("Les clés de ta Switch (prod.keys)").blocking_pick_file() else {
        return Ok(false);
    };
    let chemin = f.into_path().map_err(|e| e.to_string())?;
    retro_de(&app).cles_switch(&chemin).map(|_| true)
}

#[tauri::command]
pub fn retro_etat_switch(retro: EtatRetro<'_>) -> serde_json::Value {
    retro.etat_switch()
}

#[tauri::command]
pub fn retro_ouvrir_nextendo(retro: EtatRetro<'_>) -> Result<(), String> {
    retro.ouvrir_nextendo()
}

// ----- Manettes, invité, serveur local, mode TV -----

#[tauri::command]
pub fn retro_batteries() -> Vec<public::Batterie> {
    public::batteries()
}

#[tauri::command]
pub fn retro_entrer_invite(retro: EtatRetro<'_>) -> Result<squad_retro::avatar::Compte, String> {
    retro.entrer_invite()
}

#[tauri::command]
pub fn retro_sortir_invite(retro: EtatRetro<'_>) {
    retro.sortir_invite()
}

#[tauri::command]
pub fn retro_serveur_local(serveur: tauri::State<'_, Option<Arc<ServeurLocal>>>) -> Result<(InfosServeur, String), String> {
    let s = serveur.as_ref().ok_or("Le serveur local n'a pas pu démarrer (port occupé ?).")?;
    Ok((s.infos(), s.adresse_obs()))
}

#[tauri::command]
pub fn retro_plein_ecran(app: AppHandle, actif: bool) -> Result<(), String> {
    let f = app.get_webview_window("retro").ok_or("Fenêtre introuvable.")?;
    f.set_fullscreen(actif).map_err(|e| e.to_string())
}

/// Les commandes de ce module, pour build.rs et la capacité de la fenêtre.
#[cfg(test)]
pub const NOMS: [&str; 37] = [
    "retro_ouvrir_dossier_jeux",
    "retro_cles_switch",
    "retro_etat_switch",
    "retro_ouvrir_nextendo",
    "retro_reglages_public",
    "retro_activer_optionnel",
    "retro_ranger",
    "retro_ranger_comme",
    "retro_choisir_a_ranger",
    "retro_verifier_dump",
    "retro_guide_dump",
    "retro_chercher_imports",
    "retro_chercher_import_dans",
    "retro_importer",
    "retro_retirer_dossier",
    "retro_importer_sauvegarde_console",
    "retro_verifier_invitation",
    "retro_carnet",
    "retro_ecrire_carnet",
    "retro_reglages_communaute",
    "retro_proposer_reglages",
    "retro_manette_communaute",
    "retro_proposer_manette",
    "retro_clip",
    "retro_ouvrir_clips",
    "retro_diffusion_hote",
    "retro_diffusion_arreter",
    "retro_diffusion_accepter",
    "retro_diffusion_appairer",
    "retro_diffusion_recevoir",
    "retro_batteries",
    "retro_entrer_invite",
    "retro_sortir_invite",
    "retro_serveur_local",
    "retro_plein_ecran",
    "retro_ouvrir_lien",
    "retro_etat",
];

#[cfg(test)]
mod tests {
    #[test]
    fn toutes_les_commandes_sont_declarees() {
        let build = include_str!("../build.rs");
        let droits = include_str!("../capabilities/retro.json");
        for n in super::NOMS {
            assert!(build.contains(&format!("\"{n}\"")), "{n} manque dans build.rs");
            let permission = format!("allow-{}", n.replace('_', "-"));
            assert!(droits.contains(&format!("\"{permission}\"")), "{permission} manque dans capabilities/retro.json");
        }
    }
}
