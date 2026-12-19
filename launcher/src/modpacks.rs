//! Modpacks: import a Java modpack (a Modrinth `.mrpack`, a CurseForge zip, an instance folder),
//! show what Horizon runs of it, port that on this computer from the player's own downloads, and
//! play it as a profile of its own (docs/modpacks.md).
//!
//! Each pack lives in `ports/<slug>/` in the game's home: the work folder `horizon-port-pack`
//! writes (pack.json, inventory, the jars, the carried-over mods, the coverage report) and
//! `home/`, the profile's own saves and options. Nothing is uploaded or shared: mod jars are
//! often All Rights Reserved, so the ports stay on the player's machine.
use crate::backend;
use crate::browser::horizon::pack as horizon_pack;
use horizon_port_pack::{
    fetch::{Fetched, How},
    import::Pack,
    pipeline::{self, Log},
    report::{Row, Status},
    resourcepacks::{self, Report as ResourceReport, State},
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where imported packs live.
pub fn ports_dir() -> PathBuf {
    backend::game_home().join("ports")
}

/// The installed Modrinth App profiles in its default data directory (plus its legacy one).
/// Modrinth's newer builds keep profile metadata in their own database, so this deliberately
/// reads only the profile folders and never opens or changes that database.
pub fn modrinth_profiles() -> Vec<(String, PathBuf)> {
    let Some(data) = dirs::data_dir() else {
        return Vec::new();
    };
    let roots = [
        data.join("ModrinthApp").join("profiles"),
        data.join("ModrinthApp").join("profiles").join("profiles"),
        data.join("com.modrinth.theseus").join("profiles"),
        data.join("com.modrinth.theseus").join("profiles").join("profiles"),
    ];
    let mut profiles = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || !is_game_profile(&path) {
                continue;
            }
            let name = fs::read_to_string(path.join("profile.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .and_then(|value| value["name"].as_str().map(str::to_owned))
                .filter(|name| !name.trim().is_empty())
                .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "Modrinth profile".into());
            if !profiles.iter().any(|(_, existing)| existing == &path) {
                profiles.push((name, path));
            }
        }
    }
    profiles.sort_by_key(|(name, _)| name.to_ascii_lowercase());
    profiles
}

/// A Modrinth profile may put the actual game folder in .minecraft, minecraft, or its root.
fn is_game_profile(profile: &Path) -> bool {
    [".minecraft", "minecraft", "."].iter().any(|part| {
        let game = profile.join(part);
        ["mods", "resourcepacks", "versions"]
            .iter()
            .any(|folder| game.join(folder).is_dir())
            || game.join("options.txt").is_file()
            || game.join("saves").is_dir()
    })
}

/// A pack's folder name: its name in lowercase words joined by dashes.
pub fn slug(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if words.is_empty() {
        "pack".into()
    } else {
        words.join("-")
    }
}

/// An imported pack, as its work folder has it.
pub struct Imported {
    pub slug: String,
    pub work: PathBuf,
    pub pack: Pack,
    pub rows: Vec<Row>,
    pub fetched: Fetched,
    /// The carried-over mods the profile loads.
    pub mods: Vec<PathBuf>,
    /// Mods left off, with why: a ported one an earlier one owns a namespace of, or one whose
    /// jar only CurseForge serves (CurseForge downloads coming soon).
    pub left_off: Vec<String>,
    /// The mods the port step gets and carries over (content, data tier).
    pub portable: usize,
    /// Ordinary resource packs staged for this profile; enabling them is the player's choice.
    pub resourcepacks: usize,
    /// Index-listed resource packs the port step can obtain (separate from Java mods).
    pub indexed_resources: usize,
    /// Client-side Java mod JAR entries in the imported pack, whether already local or still to fetch.
    pub java_mod_files: usize,
    /// Original Java mod JARs actually retained in this profile's own jars/ directory.
    pub retained_java_mods: usize,
}

impl Imported {
    /// Every imported profile can start the Rust game, even if none of its Java mods have
    /// a native port. Java mod JARs are retained separately and are not passed to the game.
    pub fn can_play(&self) -> bool {
        true
    }
    /// Only content that the Rust pipeline can actually convert, plus indexed resource packs.
    /// Java code JARs are not Rust-portable merely because they are present in the profile.
    pub fn can_port(&self) -> bool {
        self.portable > 0 || self.indexed_resources > 0
    }
    pub fn title(&self) -> &str {
        if self.pack.name.is_empty() {
            &self.slug
        } else {
            &self.pack.name
        }
    }
    pub fn count(&self, status: Status) -> usize {
        self.rows.iter().filter(|r| r.status == status).count()
    }
    /// "Minecraft 1.21.1 · neoforge 21.1.259 · 496 mods".
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.pack.minecraft.is_empty() {
            parts.push(format!("Minecraft {}", self.pack.minecraft));
        }
        if !self.pack.loader.is_empty() {
            parts.push(format!("{} {}", self.pack.loader, self.pack.loader_version));
        }
        parts.push(crate::i18n::trf(
            "{count} files",
            &[(
                "count",
                &self.rows.len().max(self.pack.files.len()).to_string(),
            )],
        ));
        parts.join("  ·  ")
    }
    /// What getting the jars did, in one line, or None before it ran.
    pub fn jars(&self) -> Option<String> {
        if self.fetched.files.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        for (how, what) in [
            (How::Downloaded, "downloaded"),
            (How::Local, "copied from your folder"),
            (How::Present, "already here"),
            (
                How::NeedsKey,
                "only on CurseForge (CurseForge downloads coming soon: choose your installed \
                 instance instead)",
            ),
            (How::NotFound, "not found"),
            (How::Failed, "failed"),
        ] {
            let n = self.fetched.count(how);
            if n > 0 {
                parts.push(format!("{n} {}", crate::i18n::tr(what)));
            }
        }
        Some(crate::i18n::trf(
            "Jars: {summary}.",
            &[("summary", &parts.join(", "))],
        ))
    }
}

/// Reads the pack in `work`.
pub fn load(work: &Path) -> Result<Imported, String> {
    let pack: Pack = pipeline::read_json(&work.join("pack.json"))?;
    let rows: Vec<Row> = pipeline::read_json(&work.join("coverage.json")).unwrap_or_default();
    let records: Vec<horizon_port_pack::inventory::Record> =
        pipeline::read_json(&work.join("inventory.json")).unwrap_or_default();
    let (mods, mut left_off) = pipeline::loadable(&carried(work));
    let fetched = Fetched::load(work);
    left_off.extend(
        fetched
            .files
            .iter()
            .filter(|o| o.how == How::NeedsKey)
            .map(|o| format!("{}: CurseForge downloads coming soon", o.key)),
    );
    let resources = ResourceReport::load(work);
    let profile: ResourceReport =
        pipeline::read_json(&work.join("profile-resourcepacks.json")).unwrap_or_default();
    for (path, outcome) in resources.files.iter().chain(&profile.files) {
        if matches!(
            outcome.state,
            State::Conflict | State::Failed | State::Missing | State::Unsupported
        ) {
            left_off.push(format!("{path}: {:?}: {}", outcome.state, outcome.detail));
        }
    }
    left_off.sort();
    left_off.dedup();
    let resourcepacks = resourcepacks::available(work).len();
    let indexed_resources = pack
        .files
        .iter()
        .filter(|f| f.kind() == "resourcepacks" && f.client != "unsupported")
        .count();
    let java_mod_files = pack
        .files
        .iter()
        .filter(|f| {
            f.kind() == "mods"
                && f.path.to_ascii_lowercase().ends_with(".jar")
                && f.client != "unsupported"
        })
        .count();
    let retained_java_mods = records
        .iter()
        .filter(|r| {
            r.path.starts_with("mods/")
                && r.path.to_ascii_lowercase().ends_with(".jar")
                && r.jar.is_some()
        })
        .count();
    Ok(Imported {
        resourcepacks,
        indexed_resources,
        java_mod_files,
        retained_java_mods,
        slug: work
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        work: work.to_path_buf(),
        pack,
        rows,
        fetched,
        mods,
        left_off,
        portable: records.iter().filter(|r| pipeline::portable(r)).count(),
    })
}

/// Local Java profile candidates for an installed instance. This never downloads files.
pub fn java_fallback_options(work: &Path) -> Result<Vec<horizon_port_pack::import::InstalledGame>, String> {
    let pack: Pack = pipeline::read_json(&work.join("pack.json"))?;
    if let Some(installed) = pack.installed {
        return Ok(vec![installed]);
    }
    let source = pack.source_instance.ok_or_else(|| {
        "This import has no original installed instance folder. Browse for the installed Modrinth instance instead of an archive.".to_string()
    })?;
    horizon_port_pack::import::installed_java_profiles(
        &source,
        &pack.minecraft,
        &pack.loader,
    )
}

/// Resolve a player's explicit local Java profile choice and verify its version JSON exists.
pub fn java_fallback_profile(
    work: &Path,
    version_id: &str,
) -> Result<horizon_port_pack::import::InstalledGame, String> {
    let options = java_fallback_options(work)?;
    options
        .into_iter()
        .find(|profile| profile.version_id == version_id)
        .ok_or_else(|| format!(
            "The selected Java profile {version_id:?} is not an installed profile for this instance."
        ))
}

/// The original installed Java profile behind a Rust-converted pack. Returned only when
/// an exact local loader profile is identified or explicitly selected; no game files are fetched.
pub fn java_fallback(work: &Path) -> Result<horizon_port_pack::import::InstalledGame, String> {
    let pack: Pack = pipeline::read_json(&work.join("pack.json"))?;
    let source = pack.installed.ok_or_else(|| {
        if pack.format == "instance" {
            "Nexora could not safely identify this instance's exact local Minecraft/loader profile. Newer Modrinth App versions store that selection in app.db; the Java fallback is disabled rather than starting the wrong profile.".to_string()
        } else {
            "This import came from an archive, not an installed Java instance. Import the original Modrinth instance folder to enable Java fallback.".to_string()
        }
    })?;
    if !source.game_dir.is_dir() {
        return Err(format!(
            "The original Modrinth instance folder is missing: {}",
            source.game_dir.display()
        ));
    }
    if source.version_id.is_empty()
        || !source
            .version_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
    {
        return Err("The imported instance has an invalid local version profile id.".into());
    }
    let version = source
        .minecraft_dir
        .join("versions")
        .join(&source.version_id)
        .join(format!("{}.json", source.version_id));
    if !version.is_file() {
        return Err(format!(
            "The original Java loader profile is missing: {}. Open this instance once in Modrinth App so it can finish installing its local files.",
            version.display()
        ));
    }
    Ok(source)
}

/// Every imported pack, by name.
pub fn list() -> Vec<Imported> {
    list_in(&ports_dir())
}

pub(crate) fn list_in(ports: &Path) -> Vec<Imported> {
    let mut packs: Vec<Imported> = fs::read_dir(ports)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| load(&e.path()).ok())
        .collect();
    packs.sort_by_key(|p| p.title().to_ascii_lowercase());
    packs
}

/// The carried-over mods in a work folder (`mods/<id>/carry/` with its manifest).
pub fn carried(work: &Path) -> Vec<PathBuf> {
    let mut mods: Vec<PathBuf> = fs::read_dir(work.join("mods"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("carry"))
        .filter(|c| c.join("horizon-mod.toml").is_file())
        .collect();
    mods.sort();
    mods
}

/// Copies player-owned data from an installed Java profile without moving or modifying it.
/// Java-only config and script folders are retained separately; they are never activated as Rust
/// configuration or executed by the Rust game.
fn copy_profile_data(source: &Path, work: &Path, log: Log) {
    if !source.is_dir() {
        return;
    }
    let game = [".minecraft", "minecraft", "."]
        .iter()
        .map(|part| source.join(part))
        .find(|dir| dir.join("mods").is_dir() || dir.join("resourcepacks").is_dir() || dir.join("versions").is_dir())
        .unwrap_or_else(|| source.to_path_buf());
    let home = profile_home(work);
    let mut copied = Vec::new();

    for file in ["options.txt", "servers.dat", "servers.dat_old"] {
        let from = game.join(file);
        let to = home.join(file);
        if from.is_file() && !to.exists() {
            if let Err(e) = fs::create_dir_all(&home).and_then(|()| fs::copy(&from, &to).map(|_| ())) {
                log(format!("Could not copy {file}: {e}"));
            } else {
                copied.push(file.to_string());
            }
        }
    }

    for folder in ["saves", "screenshots"] {
        let from = game.join(folder);
        let to = home.join(folder);
        if from.is_dir() && !to.exists() {
            match copy_profile_tree(&from, &to) {
                Ok(()) => copied.push(folder.to_string()),
                Err(e) => log(format!("Could not copy {folder}: {e}")),
            }
        }
    }

    // These folders may contain important Java-mod settings, scripts and shader configuration.
    // Keep them with the imported profile, but outside the Rust game's active config directories.
    let compatibility = work.join("compatibility-data");
    for folder in ["config", "defaultconfigs", "kubejs", "scripts", "shaderpacks"] {
        let from = game.join(folder);
        let to = compatibility.join(folder);
        if from.is_dir() && !to.exists() {
            match copy_profile_tree(&from, &to) {
                Ok(()) => copied.push(format!("compatibility-data/{folder}")),
                Err(e) => log(format!(
                    "Could not preserve compatibility data {folder}: {e}"
                )),
            }
        }
    }

    if !copied.is_empty() {
        log(format!("Copied player data: {}", copied.join(", ")));
    }
}

/// Copies regular files and directories only; symlinks are skipped so an imported profile cannot
/// make the launcher walk outside the selected folder.
fn copy_profile_tree(source: &Path, target: &Path) -> Result<(), String> {
    fs::create_dir_all(target).map_err(|e| format!("{}: {e}", target.display()))?;
    for entry in fs::read_dir(source).map_err(|e| format!("{}: {e}", source.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        if kind.is_dir() {
            copy_profile_tree(&from, &to)?;
        } else if kind.is_file() {
            fs::copy(&from, &to)
                .map_err(|e| format!("{}: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// Imports the pack at `path` into `ports/<slug>/` and writes its coverage report from
/// metadata (Modrinth answers by file hash; nothing is downloaded yet). Importing the same pack
/// again keeps the jars and ports it already has.
pub fn import(path: &Path, log: Log) -> Result<Imported, String> {
    let pack = horizon_port_pack::import::import(path)?;
    let name = if pack.name.is_empty() || pack.name == "modlist" {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        pack.name.clone()
    };
    let work = ports_dir().join(slug(&name));
    log(format!("Importing {name} into {}", work.display()));
    pipeline::import(path, &work, log)?;
    // An installed Modrinth/Java profile becomes a separate Rust profile. Keep its worlds,
    // options and server list, and stage the original Java jars separately for future compatibility.
    // They are not activated in the Rust game; the source profile is never changed.
    copy_profile_data(path, &work, log);
    pipeline::inventory(&work, false, log)?;
    pipeline::report(&work, log)?;
    prepare_resourcepacks(&work);
    load(&work)
}

/// Ports what this computer can: the portable mods' jars (from `from` when the player has them,
/// else the pack's links or Modrinth), carried over for `resources`, then the report again.
pub fn port(
    work: &Path,
    resources: Option<&Path>,
    from: Option<&Path>,
    log: Log,
) -> Result<Imported, String> {
    pipeline::port(work, resources, from, log)?;
    prepare_resourcepacks(work);
    load(work)
}

/// What the mod browser does with a modpack: imports it, then ports what this computer can
/// (from the pack's links and Modrinth), so it plays straight away. A port that fails leaves the
/// pack imported; the error says so.
pub fn import_and_port(
    path: &Path,
    resources: Option<&Path>,
    log: Log,
) -> Result<Imported, String> {
    let pack = import(path, log)?;
    if !pack.can_port() {
        return Ok(pack);
    }
    port(&pack.work, resources, None, log)
        .map_err(|e| format!("{} is imported, but porting it failed: {e}", pack.title()))
}

/// One line on what an import and port gave: the mods carried over and the ones that weren't.
pub fn outcome(pack: &Imported) -> String {
    let not = pack.count(Status::NotYet);
    format!(
        "{} is imported{}: {} of its {} files carried over ({} ported, {} partly), {} don't \
         yet, {} aren't needed{}. {} resource packs available; enable them in Resource Packs. Its list says why.",
        pack.title(),
        if pack.mods.is_empty() {
            ""
        } else {
            " and ported"
        },
        pack.count(Status::Ported) + pack.count(Status::Partial),
        pack.rows.len(),
        pack.count(Status::Ported),
        pack.count(Status::Partial),
        not,
        pack.count(Status::NotNeeded),
        match pack.left_off.len() {
            0 => String::new(),
            n => format!("; {n} are left off (listed under the pack)"),
        },
        pack.resourcepacks,
    )
}

/// Removes an imported pack: its jars, ports and the profile's saves.
pub fn remove(work: &Path) -> Result<(), String> {
    if horizon_pack::is_pack(work) {
        return horizon_pack::remove(work);
    }
    if work.parent() != Some(ports_dir().as_path()) {
        return Err(format!("{} is not an imported pack", work.display()));
    }
    fs::remove_dir_all(work).map_err(|e| format!("{}: {e}", work.display()))
}

/// The profile's own game home: saves, options.txt, logs.
pub fn profile_home(work: &Path) -> PathBuf {
    work.join("home")
}

/// Turns the game's command into this profile: its own home (the player's options.txt is
/// copied in the first time) and only the Rust-native mods carried over from Java data.
/// Original Java mod JARs are deliberately not passed to the Rust process.
/// A registry pack (`horizon-packs/<id>/`) uses its own profile setup.
pub fn apply_profile(cmd: &mut Command, work: &Path) -> Result<(), String> {
    if horizon_pack::is_pack(work) {
        return horizon_pack::apply(cmd, work);
    }
    // Only Rust-native mods are passed to the Rust game. A Java-only/NeoForge profile is
    // still a valid Rust profile and launches the base game; its Java JARs are never executed.
    // The JVM loader and Java-to-Rust game API bridge are separate, not-yet-implemented work.
    let (mods, _) = pipeline::loadable(&carried(work));
    prepare_resourcepacks(work);
    let home = profile_home(work);
    fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let options = home.join("options.txt");
    let own = backend::game_home().join("options.txt");
    if !options.exists() && own.is_file() {
        let _ = fs::copy(own, &options);
    }
    cmd.current_dir(&home).env("HORIZON_HOME", &home);
    for m in mods {
        cmd.arg("--dev-mod").arg(m);
    }
    Ok(())
}

/// Installs the staged resource packs into the profile. A pack that cannot be installed
/// is logged and left off; it never blocks importing, porting or launching the mods.
fn prepare_resourcepacks(work: &Path) {
    let result = resourcepacks::install(work, &profile_home(work))
        .and_then(|report| pipeline::write_json(&work.join("profile-resourcepacks.json"), &report));
    if let Err(e) = result {
        eprintln!("resource packs not installed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("All the Mods 10"), "all-the-mods-10");
        assert_eq!(slug("Create: Above & Beyond!"), "create-above-beyond");
        assert_eq!(slug("  "), "pack");
    }

    #[test]
    fn jars_only_curseforge_serves_are_left_off_as_coming_soon() {
        use horizon_port_pack::fetch::Outcome;
        let work = std::env::temp_dir().join(format!("horizon-launcher-cf-{}", std::process::id()));
        let _ = fs::remove_dir_all(&work);
        fs::create_dir_all(&work).unwrap();
        pipeline::write_json(&work.join("pack.json"), &Pack::default()).unwrap();
        let fetched = Fetched {
            files: vec![Outcome {
                key: "allthemodium".into(),
                file: "mods/allthemodium.jar".into(),
                how: How::NeedsKey,
                detail: String::new(),
            }],
        };
        pipeline::write_json(&work.join("fetch.json"), &fetched).unwrap();
        let pack = load(&work).unwrap();
        assert_eq!(
            pack.left_off,
            ["allthemodium: CurseForge downloads coming soon"]
        );
        assert!(pack
            .jars()
            .unwrap()
            .contains("CurseForge downloads coming soon"));
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn java_configuration_is_preserved_outside_the_rust_game_home() {
        let root = std::env::temp_dir().join(format!(
            "horizon-launcher-compat-data-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let source = root.join("source");
        let game = source.join(".minecraft");
        let work = root.join("ports/profile");
        fs::create_dir_all(game.join("mods")).unwrap();
        fs::create_dir_all(game.join("config")).unwrap();
        fs::create_dir_all(game.join("kubejs/server_scripts")).unwrap();
        fs::write(game.join("config/example.json"), b"{\"enabled\":true}").unwrap();
        fs::write(game.join("kubejs/server_scripts/example.js"), b"// preserved").unwrap();

        let log = |_: String| {};
        copy_profile_data(&source, &work, &log);

        assert_eq!(
            fs::read(work.join("compatibility-data/config/example.json")).unwrap(),
            b"{\"enabled\":true}"
        );
        assert_eq!(
            fs::read(work.join("compatibility-data/kubejs/server_scripts/example.js")).unwrap(),
            b"// preserved"
        );
        assert!(!profile_home(&work).join("config").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_profile_has_its_own_home_and_mods() {
        let root =
            std::env::temp_dir().join(format!("horizon-launcher-pack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let work = root.join("ports/small");
        let mut empty_cmd = Command::new("true");
        apply_profile(&mut empty_cmd, &work).unwrap();
        assert_eq!(empty_cmd.get_args().count(), 0);

        let mut cmd = Command::new("true");
        for (id, namespaces) in [("a", ""), ("b", ""), ("d", "\"a\"")] {
            let carry = work.join("mods").join(id).join("carry");
            fs::create_dir_all(&carry).unwrap();
            fs::write(
                carry.join("horizon-mod.toml"),
                format!(
                    "id = \"{id}\"\nname = \"{id}\"\nversion = \"1\"\napi = \"0.2\"\n\
                     capabilities = [\"registries\"]\nnamespaces = [{namespaces}]\n"
                ),
            )
            .unwrap();
        }
        // Left out: no manifest (c), and one owning a namespace of an earlier mod (d).
        fs::create_dir_all(work.join("mods/c/carry")).unwrap();
        apply_profile(&mut cmd, &work).unwrap();
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args.len(), 4);
        assert_eq!(
            Path::new(&args[1]),
            work.join("mods").join("a").join("carry")
        );
        assert_eq!(
            Path::new(&args[3]),
            work.join("mods").join("b").join("carry")
        );
        assert_eq!(cmd.get_current_dir(), Some(profile_home(&work).as_path()));
        assert!(profile_home(&work).is_dir());
        fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn java_only_neoforge_profile_launches_rust_without_loading_java_jars() {
        let root = std::env::temp_dir().join(format!(
            "horizon-launcher-java-only-{}",
            std::process::id()
        ));
        let work = root.join("ports/neoforge-pack");
        fs::create_dir_all(work.join("jars")).unwrap();
        let jar = work.join("jars/example.jar");
        fs::write(&jar, b"example java mod").unwrap();

        let pack = Pack {
            name: "NeoForge test".into(),
            minecraft: "1.21.1".into(),
            loader: "neoforge".into(),
            loader_version: "21.1.259".into(),
            files: vec![horizon_port_pack::import::PackFile {
                path: "mods/example.jar".into(),
                client: "required".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        pipeline::write_json(&work.join("pack.json"), &pack).unwrap();
        pipeline::write_json(
            &work.join("inventory.json"),
            &[horizon_port_pack::inventory::Record {
                key: "example".into(),
                path: "mods/example.jar".into(),
                jar: Some(jar),
                ..Default::default()
            }],
        )
        .unwrap();

        let imported = load(&work).unwrap();
        assert!(imported.can_play());
        assert!(!imported.can_port());
        assert_eq!(imported.java_mod_files, 1);
        assert_eq!(imported.retained_java_mods, 1);

        let mut cmd = Command::new("true");
        apply_profile(&mut cmd, &work).unwrap();
        assert_eq!(cmd.get_args().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resource_only_profile_can_play_without_enabling_or_overwriting_packs() {
        let root = std::env::temp_dir().join(format!(
            "horizon-launcher-resource-profile-{}",
            std::process::id()
        ));
        let work = root.join("ports/looks");
        fs::create_dir_all(work.join("resourcepacks/Look")).unwrap();
        fs::write(work.join("resourcepacks/Look/pack.mcmeta"), b"{}").unwrap();
        fs::write(work.join("resourcepacks/look.zip"), b"zip").unwrap();
        pipeline::write_json(&work.join("pack.json"), &Pack::default()).unwrap();
        let home = profile_home(&work);
        fs::create_dir_all(home.join("resourcepacks")).unwrap();
        fs::write(home.join("resourcepacks/look.zip"), b"user edit").unwrap();
        fs::write(home.join("options.txt"), b"resourcePacks:[]\n").unwrap();
        let mut cmd = Command::new("true");
        apply_profile(&mut cmd, &work).unwrap();
        assert_eq!(cmd.get_args().count(), 0);
        assert_eq!(cmd.get_current_dir(), Some(home.as_path()));
        assert!(cmd
            .get_envs()
            .any(|(k, v)| k == "HORIZON_HOME" && v == Some(home.as_os_str())));
        assert!(home.join("resourcepacks/Look/pack.mcmeta").is_file());
        assert_eq!(
            fs::read(home.join("resourcepacks/look.zip")).unwrap(),
            b"user edit"
        );
        assert_eq!(
            fs::read(home.join("options.txt")).unwrap(),
            b"resourcePacks:[]\n"
        );
        let pack = load(&work).unwrap();
        assert!(pack.can_play());
        assert!(!pack.can_port());
        assert_eq!(pack.resourcepacks, 2);
        assert!(pack
            .left_off
            .iter()
            .any(|l| l.contains("Conflict") && l.contains("look.zip")));
        assert!(outcome(&pack).contains("2 resource packs available"));
        apply_profile(&mut Command::new("true"), &work).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resource_downloads_enable_port_even_when_no_mods_are_portable() {
        let root = std::env::temp_dir().join(format!(
            "horizon-launcher-resource-index-{}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        let pack = Pack {
            files: vec![horizon_port_pack::import::PackFile {
                path: "resourcepacks/look.zip".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        pipeline::write_json(&root.join("pack.json"), &pack).unwrap();
        let p = load(&root).unwrap();
        assert!(p.can_port());
        assert!(p.can_play());
        assert_eq!(p.portable, 0);
        assert_eq!(p.indexed_resources, 1);
        fs::remove_dir_all(root).unwrap();
    }
}
