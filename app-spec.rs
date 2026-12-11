// Model Viewer as the updater (dg-update) and the packager (dg-dist) know
// it. Included by mv-viewer and by xtask. Installed copies look for these
// names: see "The contract with installed copies" in the dg-app-kit README
// before changing any of them.
dg_update::app_spec! {
    name: "ModelViewer",
    env: "MODELVIEWER",
    bundle: "ModelViewer.app",
    inno_app_id: "{A6996741-020F-41AD-A27F-7EFEF650C439}",
    // Releases up to 0.9.1 had one disk image for Apple silicon and Intel.
    legacy_suffixes: &["-macos-universal.dmg"],
    // Checked at start and when asked (the auto-check setting); not on a timer.
    recheck: None,
}
