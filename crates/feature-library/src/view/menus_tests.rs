use super::*;

#[test]
fn steam_style_menu_layout_keeps_top_level_concise_and_preserves_every_command() {
    let uninstalled = GameState {
        installable: true,
        ..Default::default()
    };
    let layout = layout_commands(&uninstalled);
    assert_eq!(
        layout.primary,
        vec![GameCommand::Install, GameCommand::OpenPage]
    );
    assert_eq!(layout.favourite, Some(GameCommand::ToggleFavourite));
    assert_eq!(
        layout.manage_edit,
        vec![
            GameCommand::ToggleHidden,
            GameCommand::Edit,
            GameCommand::DownloadMetadata,
        ]
    );
    assert_eq!(
        layout.manage_shortcuts,
        vec![GameCommand::AddToSteam, GameCommand::RemoveFromSteam]
    );
    assert!(layout.manage_files.is_empty());
    assert!(layout.danger.is_empty());

    let installed = GameState {
        installed: true,
        has_install_path: true,
        ..Default::default()
    };
    let layout = layout_commands(&installed);
    assert_eq!(
        layout.primary,
        vec![
            GameCommand::Play,
            GameCommand::OpenPage,
            GameCommand::Settings,
        ]
    );
    assert_eq!(
        layout.manage_files,
        vec![
            GameCommand::Logs,
            GameCommand::OpenFolder,
            GameCommand::Verify,
        ]
    );
    assert_eq!(layout.danger, vec![GameCommand::Uninstall]);
}

#[test]
fn a_rom_game_offers_no_prefix_setup() {
    let installed = GameState {
        installed: true,
        ..Default::default()
    };
    let offers = |runner| {
        let game = crate::filter::tests::game(runner, "1", "Game", true);
        crate::view::menu_header::can_prepare_prefix(&game, &installed)
    };
    assert!(offers(irori_core::Runner::Gog));
    assert!(!offers(irori_core::Runner::Romm));
    assert!(!offers(irori_core::Runner::Emulation));
}
