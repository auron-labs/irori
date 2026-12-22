---
name: irori-packaging-ci
description: >
  Guide packaging, release channels, and CI workflow changes for Irori across
  Linux, macOS, and Windows: packaging/package.py invariants, release manifests,
  SHA256SUMS self-update contract, and .github/workflows/ updates.
---

# Packaging and CI Workflow Skill

Use this skill whenever modifying `packaging/`, `.github/workflows/`, `.github/actions/`, `.github/scripts/ci_changes.py`, or Cargo release profiles.

## Non-negotiable packaging invariants

1. **Always package both binaries (`irori` and `irori-sign-in`).** `packaging/package.py` refuses to produce a package if either executable is missing so store sign-in is never silently broken.
2. **Never link WebKitGTK or GTK3 into `irori` on Linux.** Only `irori-sign-in` links WebKitGTK 4.1; AppImage verification rejects `irori` if WebKitGTK sneaks into its dependencies.
3. **macOS dynamic library allowlist.** `validate_macos_dependencies` in `packaging/package.py` runs `otool -L` and rejects any dylib outside `/System/Library/` and `/usr/lib/` (for example Homebrew `/opt/homebrew` or `/usr/local`). Link third-party libraries statically (such as `xz2`'s `static` feature) or use Apple frameworks.
4. **Windows CRT bundling by architecture.** Bundle `vcruntime140.dll` and `vcruntime140_1.dll` on `x64`, and `vcruntime140.dll` only on `arm64` (`windows_crt_files` in `packaging/package.py`). Honor `IRORI_WINDOWS_CRT_DIR` when auto-discovery cannot locate Visual Studio redistributables.
5. **Preserve `SHA256SUMS` coverage and package naming.** `crates/app-update` verifies release downloads against `SHA256SUMS` and tests `.github/workflows/release.yml` for every `package.py` archive name. Keep x86-64 archives on plain names (`Irori-X.Y.Z-linux.tar.gz`, `Irori-X.Y.Z-windows.zip`) and arm64 archives suffixed (`-arm64`, or `-aarch64` for AppImages).
6. **Desktop and Flatpak metadata parity.** Keep `packaging/app.irori.Irori.desktop`, `packaging/linux/app.irori.Irori.metainfo.xml`, `packaging/flatpak/app.irori.Irori.yml`, and `crates/irori/Cargo.toml` (`[package.metadata.deb]` / `[package.metadata.generate-rpm]`) aligned whenever adding URL schemes, MIME types, or D-Bus permissions.

## CI and release workflow rules

1. **Keep Ruleset check names intact.** Never rename or drop required matrix entries from `.github/workflows/ci.yml` or `.github/workflows/pr-rules.yml` without coordinating the repository Ruleset.
2. **Keep docs-only PRs fast.** Verify `.github/scripts/ci_changes.py` classifies docs/skills/PR-script-only changes as `code_changed=false` while any change to `Cargo.toml`, `Cargo.lock`, `crates/`, `assets/`, `packaging/`, or build workflows triggers code CI.
3. **Never expose signing secrets to PRs.** Code signing (Developer ID / Authenticode) runs only on `v*` tags in `.github/workflows/release.yml`, never on pull requests or forks.
4. **Cross-platform Python tests.** All tests under `packaging/test_*.py` and `.github/scripts/test_*.py` must pass on Linux, macOS, and Windows (gate POSIX-only checks with `sys.platform`, `os.name`, and `shutil.which`, and write fixtures with `newline="\n"` when testing byte budgets).

## Verification commands

```bash
python3 -m unittest discover -s packaging -p "test_*.py"
python3 -m unittest discover -s .github/scripts -p "test_*.py"
python3 .github/scripts/check_agent_docs.py
```

## Examples

<example>
<input>Add a new D-Bus permission to the Linux desktop entry and Flatpak manifest for active-monitor capture.</input>
<output>
1. Add `X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2` to `packaging/app.irori.Irori.desktop`.
2. Add `--talk-name=org.kde.KWin.ScreenShot2` next to `org.kde.KWin` in `packaging/flatpak/app.irori.Irori.yml`.
3. Add a regression assertion in `packaging/test_package.py` confirming the `.desktop` file carries the key.
4. Run `python3 -m unittest discover -s packaging -p "test_*.py"` and `python3 .github/scripts/check_agent_docs.py`.
</output>
</example>

<example>
<input>Add a new archive target to packaging/package.py and .github/workflows/release.yml.</input>
<output>
1. Follow existing x86-64 plain / arm64 `-arm64` naming in `packaging/package.py` and keep both `irori` and `irori-sign-in` required.
2. Add the new asset to `SHA256SUMS` generation in `.github/workflows/release.yml` and update `packaging/release_manifests.py` if any channel consumes it.
3. Run `python3 -m unittest discover -s packaging -p "test_*.py"` and `cargo test --locked -p irori-app-update --profile ci`.
</output>
</example>

## Runtime and build dependencies

A dependency that only exists on the developer's machine breaks every package format silently, so declare each external program, system library, test dependency or `packaging/` file together with its packaging.

### External Programs

- Look programs up through `irori_core::host::find_program`, `find_preferred_program`, or `CommandSpec::new` with a literal name, so `packaging/test_nix_packaging.py` can inventory them.
- A program Irori needs for a feature to work goes on the wrapper `PATH` in `nix/irori-unwrapped.nix` (one line with a short reason) and in `NIX_PATH` in `packaging/test_nix_packaging.py`; add it to the Flatpak modules or `depends`/`optdepends`/`Requires`/`Recommends` of the other packages as fits.
- A program the user installs on purpose (`gamescope`, `mangohud`, Steam, Flatpak) goes in `USER_INSTALLED`, and the UI must say what is missing instead of failing; base system tools go in `HOST_BASE`, Windows and macOS programs in `OTHER_OS`.
- Keep `umu-launcher` and the Steam runtime wrapper behind `isx86_64` until the flake's `nixos-unstable` pin evaluates them for `aarch64-linux` (`nix flake check --no-build --all-systems`).

### Libraries and Build Inputs

- A new `-sys` crate or `pkg-config` probe needs the library in `buildInputs` of `nix/irori-unwrapped.nix` (the dev shell inherits them) and in `BuildRequires`/`makedepends` of the Fedora and Arch packages.
- A library loaded at runtime with `dlopen` (GL, Vulkan, Wayland) goes in the `patchelf --add-rpath` list in `postFixup`, not `buildInputs`.
- Libraries that Wine or native games load belong in `extraLibraries` of `nix/irori.nix`.

### Files Under `packaging/`

- Renaming or adding a desktop file, icon, metainfo file, or session file updates `postInstall` in `nix/irori-unwrapped.nix`, `nix/irori.nix`, the Flatpak manifest, and the path lists in `.github/scripts/ci_changes.py`; `packaging/test_nix_packaging.py` fails on a path the Nix files no longer find.
- The Nix source is a `lib.fileset`: a file read at build time (`include_str!`, `include_bytes!`, build scripts) outside `assets/`, `crates/`, and `packaging/` must be added to it.

### Tests in the Nix Sandbox

- `nix build .#checks.x86_64-linux.irori-unwrapped` runs the workspace suite with `cargo nextest` and the `ci` profile, without network, without a writable `$HOME` or XDG folders, and without a display.
- A test that needs a program or data at run time adds it to `nativeCheckInputs` (today `cacert` for the platform TLS verifier, `perl` and `procps` for process tests), never to the runtime `PATH`.
- A test failing only there reaches the network, the real home folder, or host state (disk space, installed programs, CPU architecture): fix the test so it is hermetic, or derive its expectation from the host (`Host::current()`, `flatpak::is_available()`), instead of skipping it.
