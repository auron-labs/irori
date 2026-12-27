//! `EmulationPort` implementation backed by `irori_emulation::EmulationStore`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, Store as _};
use irori_emulation::EmulationStore;
use irori_engines::cheevos;
use irori_ui::store_ports::emulation::{
    EmulationPort, EmulatorSignIn, FolderScanSummary, LaunchBoxGame, LaunchBoxStatus, RomEntry,
    ScummvmUpsertItem, ScummvmUpsertReport,
};

struct EmulationPortImpl(Arc<EmulationStore>);

fn map_preview(
    store: &EmulationStore,
    (entries, unrecognized): (Vec<irori_emulation::RomEntry>, usize),
) -> (Vec<(RomEntry, Option<String>)>, usize) {
    let mapped = entries
        .into_iter()
        .map(|e| (from_rom_entry(e.clone()), store.preview_cover(&e)))
        .collect();
    (mapped, unrecognized)
}

pub(super) fn new(store: Arc<EmulationStore>) -> Arc<dyn EmulationPort> {
    Arc::new(EmulationPortImpl(store))
}

fn from_rom_entry(e: irori_emulation::RomEntry) -> RomEntry {
    RomEntry {
        app_name: e.app_name,
        system: e.system,
        title: e.title,
        tags: e.tags,
        path: e.path,
        discs: e.discs,
        size: e.size,
        stem: e.stem,
        root: e.root,
    }
}

fn to_rom_entry(e: RomEntry) -> irori_emulation::RomEntry {
    irori_emulation::RomEntry {
        app_name: e.app_name,
        system: e.system,
        title: e.title,
        tags: e.tags,
        path: e.path,
        discs: e.discs,
        size: e.size,
        stem: e.stem,
        root: e.root,
        exo: None,
        scummvm: None,
    }
}

#[irori_core::async_trait]
impl EmulationPort for EmulationPortImpl {
    fn has_games(&self) -> bool {
        !self.0.games().is_empty()
    }

    fn scan_report(&self) -> Vec<FolderScanSummary> {
        self.0
            .scan_report()
            .into_iter()
            .map(|r| FolderScanSummary {
                path: r.path,
                root: r.root,
                resolved_system: r.resolved_system,
                overridden: r.overridden,
                games: r.games,
                unrecognized_no_folder_system: r.unrecognized_no_folder_system,
                unrecognized_ambiguous: r.unrecognized_ambiguous,
            })
            .collect()
    }

    fn scan_folder_preview(&self, folder: &Path) -> Vec<RomEntry> {
        self.0
            .scan_folder_preview(folder)
            .into_iter()
            .map(from_rom_entry)
            .collect()
    }

    fn preview_for_system(
        &self,
        folder: &Path,
        system: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        map_preview(&self.0, self.0.preview_for_system(folder, system))
    }
    fn scan_folder_preview_report_for_system(
        &self,
        folder: &Path,
        system_override: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        map_preview(
            &self.0,
            self.0
                .scan_folder_preview_report_for_system(folder, system_override),
        )
    }
    fn scan_files_preview_report_for_system(
        &self,
        files: &[PathBuf],
        system_override: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        map_preview(
            &self.0,
            self.0
                .scan_files_preview_report_for_system(files, system_override),
        )
    }

    fn parse_rom_title(&self, raw: &str) -> String {
        irori_emulation::parse_name(raw).title
    }

    fn has_dos_program(&self, folder: &Path) -> bool {
        irori_emulation::dos_program(folder).is_some()
    }

    async fn add_game(
        &self,
        path: &Path,
        system: Option<&str>,
        title: Option<String>,
    ) -> Result<GameId> {
        self.0.add_game(path, system, title).await
    }

    async fn add_games_batch(&self, entries: Vec<RomEntry>) -> Result<Vec<GameId>> {
        self.0
            .add_games_batch(entries.into_iter().map(to_rom_entry).collect())
            .await
    }

    fn scummvm_targets(&self) -> HashMap<String, PathBuf> {
        self.0.scummvm_targets()
    }

    async fn upsert_scummvm_entries(
        &self,
        items: Vec<ScummvmUpsertItem>,
    ) -> Result<ScummvmUpsertReport> {
        let mapped = items
            .into_iter()
            .map(|i| irori_emulation::ScummvmUpsertItem {
                title: i.title,
                tags: i.tags,
                stem: i.stem,
                path: i.path,
                meta: irori_emulation::ScummvmMeta {
                    target: i.meta.target,
                    from_config: i.meta.from_config,
                    game_id: i.meta.game_id,
                    engine_id: i.meta.engine_id,
                    config_path: i.meta.config_path,
                },
            })
            .collect();
        let report = self.0.upsert_scummvm_entries(mapped).await?;
        Ok(ScummvmUpsertReport {
            imported: report.imported,
            updated: report.updated,
            unchanged: report.unchanged,
            ids: report.ids,
        })
    }

    fn launchbox_status(&self) -> LaunchBoxStatus {
        match self.0.launchbox_status() {
            irori_emulation::LaunchBoxStatus::Ready => LaunchBoxStatus::Ready,
            irori_emulation::LaunchBoxStatus::Downloading => LaunchBoxStatus::Downloading,
            irori_emulation::LaunchBoxStatus::Missing => LaunchBoxStatus::Missing,
        }
    }

    async fn download_launchbox(&self) -> Result<()> {
        self.0.download_launchbox().await
    }

    fn launchbox_game(&self, app_name: &str) -> Option<LaunchBoxGame> {
        self.0.launchbox_game(app_name)
    }

    async fn search_launchbox(&self, app_name: &str, query: &str) -> Result<Vec<LaunchBoxGame>> {
        self.0.search_launchbox(app_name, query).await
    }

    async fn search_launchbox_system(
        &self,
        system: &str,
        query: &str,
    ) -> Result<Vec<LaunchBoxGame>> {
        self.0.search_launchbox_system(system, query).await
    }

    fn retro_login_input(&self, username: &str, api_key: &str) -> String {
        irori_emulation::retro::login_input(username, api_key)
    }

    async fn retro_sign_in_emulators(
        &self,
        username: &str,
        password: &str,
        hardcore: bool,
        options: cheevos::SignInOptions,
    ) -> Result<Vec<EmulatorSignIn>> {
        let list = irori_emulation::retro::sign_in_emulators_with_options(
            username, password, hardcore, options,
        )
        .await?;
        Ok(list
            .into_iter()
            .map(|r| EmulatorSignIn {
                engine: r.engine,
                name: r.name,
                result: r.result,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn folder_preview_report_preserves_exo_local_cover_art() {
        let dir = tempfile::tempdir().unwrap();
        let exo = dir.path().join("eXoDOS");
        let xml = r#"<LaunchBox>
  <Game>
    <Title>DOOM</Title>
    <Platform>MS-DOS</Platform>
    <ApplicationPath>eXo\eXoDOS\!dos\doom\DOOM (1993).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
        touch(&exo.join("Data/Platforms/MS-DOS.xml"), xml.as_bytes());
        touch(&exo.join("eXo/eXoDOS/!dos/doom/dosbox.conf"), b"[autoexec]");
        touch(&exo.join("eXo/eXoDOS/doom/DOOM.EXE"), b"MZ");
        touch(
            &exo.join("Images/MS-DOS/Box - Front/DOOM-01.png"),
            b"\x89PNG\r\n\x1a\n",
        );

        let store = EmulationStore::with_dirs(
            irori_core::EventBus::new(),
            Arc::new(|| Arc::new(irori_core::AppSettings::default())),
            dir.path().join("config"),
            dir.path().join("cache"),
        );
        let port = new(store);
        let (entries, unrecognized) = port.scan_folder_preview_report(&exo);
        assert_eq!(unrecognized, 0);
        let (_, cover) = entries
            .iter()
            .find(|(e, _)| e.title == "DOOM")
            .expect("DOOM entry discovered in eXoDOS root");
        let url = cover
            .as_deref()
            .expect("eXoDOS local cover must be preserved across EmulationPort");
        assert!(
            url.starts_with("file://") && url.ends_with("DOOM-01.png"),
            "expected local file:// cover URL, got {url}"
        );
    }

    #[tokio::test]
    async fn emulation_port_scummvm_upsert_and_helpers_work_offline() {
        let dir = tempfile::tempdir().unwrap();
        let store = EmulationStore::with_dirs(
            irori_core::EventBus::new(),
            Arc::new(|| Arc::new(irori_core::AppSettings::default())),
            dir.path().join("config"),
            dir.path().join("cache"),
        );
        let port = new(store);

        assert!(!port.has_games());
        assert_eq!(
            irori_ui::store_ports::emulation::RETRO_SLOT,
            irori_emulation::retro::SLOT
        );
        assert!(port.scan_report().is_empty());
        assert_eq!(port.launchbox_status(), LaunchBoxStatus::Missing);
        assert_eq!(port.parse_rom_title("Super Metroid (USA)"), "Super Metroid");
        assert!(!port.has_dos_program(dir.path()));

        let rom_dir = dir.path().join("snes");
        let rom_file = rom_dir.join("Super Metroid (USA).sfc");
        touch(&rom_file, b"ROMDATA");
        let preview = port.scan_folder_preview(&rom_dir);
        assert_eq!(preview.len(), 1);
        assert_eq!(preview[0].title, "Super Metroid");
        assert_eq!(preview[0].system, "snes");
        assert_eq!(preview[0].path, rom_file);
        let added = port
            .add_game(&rom_file, Some("snes"), Some("Super Metroid".into()))
            .await
            .unwrap();
        assert_eq!(added.runner, irori_core::Runner::Emulation);
        assert!(port.has_games());

        let login_json = port.retro_login_input("alice", "0123456789abcdef0123456789abcdef");
        assert!(login_json.contains("\"alice\""));

        let game_dir = dir.path().join("monkey");
        std::fs::create_dir_all(&game_dir).unwrap();
        touch(&game_dir.join("MONKEY.000"), b"data");
        let report = port
            .upsert_scummvm_entries(vec![ScummvmUpsertItem {
                title: "The Secret of Monkey Island".into(),
                tags: vec!["DOS".into()],
                stem: "monkey".into(),
                path: game_dir.clone(),
                meta: irori_ui::store_ports::emulation::ScummvmMeta {
                    target: "monkey-vga".into(),
                    from_config: true,
                    game_id: Some("monkey".into()),
                    engine_id: Some("scumm".into()),
                    config_path: Some(dir.path().join("scummvm.ini")),
                },
            }])
            .await
            .unwrap();
        assert_eq!(report.imported, 1);
        assert_eq!(report.ids.len(), 1);
        assert!(port.has_games());
        assert_eq!(port.scummvm_targets().get("monkey-vga"), Some(&game_dir));
    }
}
