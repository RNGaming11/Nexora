//! Step 1, import: a Modrinth `.mrpack`, a CurseForge zip, an instance
//! folder (Prism / MultiMC, or a plain `mods/` folder), or a Crash Assistant
//! `modlist.json` (the list packs such as ATM10 publish) to `pack.json`.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Pack {
    pub name: String,
    /// `mrpack`, `curseforge` or `instance`.
    pub format: String,
    pub minecraft: String,
    /// `neoforge`, `forge`, `fabric` or `quilt`.
    pub loader: String,
    pub loader_version: String,
    pub files: Vec<PackFile>,
    /// Override files by top folder (`config`, `kubejs`, ...).
    pub overrides: BTreeMap<String, usize>,
    /// A CurseForge zip's files by project and file id only: how many its
    /// manifest lists, when the files came from the pack's own mod list.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub curseforge_files: usize,
    /// Local files for an installed source instance. Archive imports have no source runtime.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<InstalledGame>,
    /// Original instance directory, used to offer an explicit local Java version-profile choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_instance: Option<PathBuf>,
}

/// The original Java installation to use as a fallback when some mods cannot be converted.
/// These paths always point to player-owned local files; the importer never fetches game files.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstalledGame {
    pub game_dir: PathBuf,
    pub minecraft_dir: PathBuf,
    pub version_id: String,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Where Crash Assistant keeps its list in an instance (and in the
/// overrides of packs that ship it, such as All the Mods 10).
pub const MODLIST: &str = "config/crash_assistant/modlist.json";

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PackFile {
    /// Path in the instance (`mods/create-1.21.1-6.0.4.jar`).
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    /// `required`, `optional` or `unsupported`; empty when not stated.
    pub client: String,
    pub server: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downloads: Vec<String>,
    /// CurseForge project and file ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curseforge: Option<(u64, u64)>,
    /// The mod id, name and version a mod list states (`modlist.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The jar on disk (instances only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jar: Option<PathBuf>,
}

impl PackFile {
    /// `mods`, `resourcepacks`, `shaderpacks`, `datapacks`...
    pub fn kind(&self) -> &str {
        self.path.split('/').next().unwrap_or("")
    }
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

const LOADERS: [(&str, &str); 4] = [
    ("neoforge", "neoforge"),
    ("forge", "forge"),
    ("fabric-loader", "fabric"),
    ("quilt-loader", "quilt"),
];

pub fn import(path: &Path) -> Result<Pack, String> {
    if path.is_dir() {
        return instance(path);
    }
    if path.extension().is_some_and(|e| e == "json") {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let list: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        return modlist(&list);
    }
    let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(index) = read_json(&mut zip, "modrinth.index.json")? {
        return Ok(mrpack(&index, &names(&zip)));
    }
    if let Some(manifest) = read_json(&mut zip, "manifest.json")? {
        let mut pack = curseforge(&manifest, &names(&zip));
        // The manifest names files only by CurseForge ids, which need a key
        // to resolve; the pack's own mod list names them and gives their
        // SHA-1s, so Modrinth can answer for most.
        let root = manifest["overrides"].as_str().unwrap_or("overrides");
        if let Some(list) = read_json(&mut zip, &format!("{root}/{MODLIST}"))? {
            pack.curseforge_files = pack.files.len();
            pack.files = modlist(&list)?.files;
        }
        return Ok(pack);
    }
    Err(format!(
        "{}: neither modrinth.index.json nor manifest.json",
        path.display()
    ))
}

fn names(zip: &zip::ZipArchive<fs::File>) -> Vec<String> {
    zip.file_names().map(str::to_owned).collect()
}

fn read_json(zip: &mut zip::ZipArchive<fs::File>, name: &str) -> Result<Option<Value>, String> {
    let Ok(mut entry) = zip.by_name(name) else {
        return Ok(None);
    };
    let mut text = String::new();
    entry
        .read_to_string(&mut text)
        .map_err(|e| format!("{name}: {e}"))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map(Some)
        .map_err(|e| format!("{name}: {e}"))
}

fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}

/// Override files by top folder, below any of `roots`.
fn overrides(names: &[String], roots: &[&str]) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for name in names.iter().filter(|n| !n.ends_with('/')) {
        for root in roots {
            if let Some(rest) = name.strip_prefix(root).and_then(|r| r.strip_prefix('/')) {
                let top = rest.split('/').next().unwrap_or(rest);
                *out.entry(top.to_owned()).or_default() += 1;
            }
        }
    }
    out
}

pub fn mrpack(index: &Value, names: &[String]) -> Pack {
    let deps = &index["dependencies"];
    let (loader, loader_version) = LOADERS
        .iter()
        .find_map(|(key, name)| Some((name.to_string(), deps.get(*key)?.as_str()?.to_owned())))
        .unwrap_or_default();
    let files = index["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| PackFile {
            path: str_of(f, "path"),
            sha1: f["hashes"]["sha1"].as_str().map(str::to_owned),
            client: str_of(&f["env"], "client"),
            server: str_of(&f["env"], "server"),
            downloads: f["downloads"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|d| d.as_str().map(str::to_owned))
                .collect(),
            ..PackFile::default()
        })
        .collect();
    Pack {
        name: str_of(index, "name"),
        format: "mrpack".into(),
        minecraft: str_of(deps, "minecraft"),
        loader,
        loader_version,
        files,
        overrides: overrides(
            names,
            &["overrides", "client-overrides", "server-overrides"],
        ),
        ..Pack::default()
    }
}

pub fn curseforge(manifest: &Value, names: &[String]) -> Pack {
    let primary = manifest["minecraft"]["modLoaders"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|l| l["primary"].as_bool().unwrap_or(true))
        .map(|l| str_of(l, "id"))
        .unwrap_or_default();
    let (loader, loader_version) = primary.split_once('-').unwrap_or((&primary, ""));
    let files = manifest["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            let (p, id) = (f["projectID"].as_u64(), f["fileID"].as_u64());
            PackFile {
                path: format!("mods/curseforge-{}-{}", p.unwrap_or(0), id.unwrap_or(0)),
                // CurseForge states no side; its API needs a key, so names
                // come from the user's installed instance (import that).
                curseforge: p.zip(id),
                ..PackFile::default()
            }
        })
        .collect();
    let root = manifest["overrides"].as_str().unwrap_or("overrides");
    Pack {
        name: str_of(manifest, "name"),
        format: "curseforge".into(),
        minecraft: str_of(&manifest["minecraft"], "version"),
        loader: loader.to_owned(),
        loader_version: loader_version.to_owned(),
        files,
        overrides: overrides(names, &[root]),
        ..Pack::default()
    }
}

/// Crash Assistant's `config/crash_assistant/modlist.json`: jar name → mod
/// id, name, version and Modrinth SHA-1, with the loader as an entry of its
/// own. NeoForge `21.1.x` runs Minecraft 1.21.1.
pub fn modlist(list: &Value) -> Result<Pack, String> {
    let entries = list.as_object().ok_or("modlist.json: not an object")?;
    let mut pack = Pack {
        name: "modlist".into(),
        format: "modlist".into(),
        ..Pack::default()
    };
    for (key, e) in entries {
        let jar = e["jarName"].as_str().unwrap_or(key);
        if jar.ends_with("(modloader)") {
            let version = str_of(e, "version");
            let (loader, v) = version.split_once('-').unwrap_or(("", &version));
            pack.loader = loader.to_owned();
            pack.loader_version = v.to_owned();
            if loader == "neoforge" {
                let mut parts = v.split('.');
                if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
                    pack.minecraft = if b == "0" {
                        format!("1.{a}")
                    } else {
                        format!("1.{a}.{b}")
                    };
                }
            }
            continue;
        }
        let folder = if jar.ends_with(".zip") {
            "datapacks"
        } else {
            "mods"
        };
        let text = |k: &str| e[k].as_str().filter(|v| !v.is_empty()).map(str::to_owned);
        pack.files.push(PackFile {
            path: format!("{folder}/{jar}"),
            sha1: text("modrinthHash"),
            mod_id: text("modId"),
            name: text("name"),
            version: text("version"),
            ..PackFile::default()
        });
    }
    pack.files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(pack)
}

/// A Prism / MultiMC instance (`mmc-pack.json`), a game folder, or a
/// folder of jars: the jars on disk, hashed.
fn instance(dir: &Path) -> Result<Pack, String> {
    let mut pack = Pack {
        name: fs::read_to_string(dir.join("profile.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value["name"].as_str().map(str::to_owned))
            .filter(|name| !name.trim().is_empty())
            .or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default(),
        format: "instance".into(),
        ..Pack::default()
    };
    if let Ok(text) = fs::read_to_string(dir.join("mmc-pack.json")) {
        let mmc: Value = serde_json::from_str(&text).map_err(|e| format!("mmc-pack.json: {e}"))?;
        for c in mmc["components"].as_array().into_iter().flatten() {
            let version = str_of(c, "version");
            match c["uid"].as_str().unwrap_or("") {
                "net.minecraft" => pack.minecraft = version,
                "net.neoforged" => {
                    (pack.loader, pack.loader_version) = ("neoforge".into(), version)
                }
                "net.minecraftforge" => {
                    (pack.loader, pack.loader_version) = ("forge".into(), version)
                }
                "net.fabricmc.fabric-loader" => {
                    (pack.loader, pack.loader_version) = ("fabric".into(), version)
                }
                "org.quiltmc.quilt-loader" => {
                    (pack.loader, pack.loader_version) = ("quilt".into(), version)
                }
                _ => {}
            }
        }
    }
    let game = game_dir(dir)?;
    if pack.loader.is_empty() {
        pack.loader = detect_loader_from_mods(&game.join("mods"));
    }
    let detected = detect_instance_version(
        dir,
        &game,
        &pack.minecraft,
        &pack.loader,
        &pack.loader_version,
    );
    if pack.minecraft.is_empty() {
        pack.minecraft = detected.minecraft.clone();
    }
    if pack.loader.is_empty() {
        pack.loader = detected.loader.clone();
        pack.loader_version = detected.loader_version.clone();
    }
    pack.installed = detected.installed;
    pack.source_instance = Some(dir.to_path_buf());
    let mods = if game.join("mods").is_dir() {
        game.join("mods")
    } else {
        game.clone()
    };
    let mut jars: Vec<PathBuf> = fs::read_dir(&mods)
        .map_err(|e| format!("{}: {e}", mods.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jar"))
        .collect();
    jars.sort();
    for jar in jars {
        let bytes = fs::read(&jar).map_err(|e| format!("{}: {e}", jar.display()))?;
        pack.files.push(PackFile {
            path: format!(
                "mods/{}",
                jar.file_name().unwrap_or_default().to_string_lossy()
            ),
            sha1: Some(sha1_hex(&bytes)),
            jar: Some(jar),
            ..PackFile::default()
        });
    }
    for top in ["config", "kubejs", "defaultconfigs", "datapacks"] {
        let n = count_files(&game.join(top));
        if n > 0 {
            pack.overrides.insert(top.into(), n);
        }
    }
    Ok(pack)
}

/// Metadata inferred from the source instance's installed version JSON.
#[derive(Default)]
struct DetectedVersion {
    minecraft: String,
    loader: String,
    loader_version: String,
    installed: Option<InstalledGame>,
}

/// Reads the selected Minecraft and loader from the source instance metadata and its local
/// version files. Modrinth App keeps shared version profiles under app-level `meta/versions`;
/// because those are shared across instances, the importer only chooses one when the instance's
/// own metadata narrows it to a unique profile. It never picks an arbitrary shared version.
fn detect_instance_version(
    profile: &Path,
    game: &Path,
    known_minecraft: &str,
    known_loader: &str,
    known_loader_version: &str,
) -> DetectedVersion {
    let mut metadata = Vec::new();
    for file in ["profile.json", "instance.json"] {
        for path in [profile.join(file), game.join(file)] {
            if let Ok(text) = fs::read_to_string(path) {
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    metadata.push(value);
                }
            }
        }
    }

    let mut minecraft = known_minecraft.to_owned();
    let mut expected_loader = known_loader.to_ascii_lowercase();
    let mut expected_loader_version = known_loader_version.to_owned();
    for value in &metadata {
        if minecraft.is_empty() {
            for key in ["game_version", "gameVersion", "minecraft_version", "minecraftVersion"] {
                if let Some(version) = value.get(key).and_then(Value::as_str) {
                    if !version.is_empty() {
                        minecraft = version.to_owned();
                        break;
                    }
                }
            }
        }
        if expected_loader.is_empty() {
            for key in ["loader", "mod_loader", "modLoader", "loader_type", "loaderType"] {
                if let Some(loader) = value.get(key).and_then(Value::as_str) {
                    let loader = normalize_loader(loader);
                    if !loader.is_empty() {
                        expected_loader = loader;
                        break;
                    }
                }
            }
        }
        if expected_loader_version.is_empty() {
            for key in ["loader_version", "loaderVersion", "mod_loader_version"] {
                if let Some(version) = value.get(key).and_then(Value::as_str) {
                    if !version.is_empty() {
                        expected_loader_version = version.to_owned();
                        break;
                    }
                }
            }
        }
    }

    let mut roots = vec![game.to_path_buf()];
    // New Modrinth App instances live in <app>/profiles/<id>, while shared
    // versions/libraries/assets live in <app>/meta. Older nested layouts are also checked.
    for ancestor in profile.ancestors().skip(1).take(4) {
        let meta = ancestor.join("meta");
        if meta.join("versions").is_dir() && !roots.contains(&meta) {
            roots.push(meta);
        }
    }

    // (root rank, Minecraft, loader kind, loader version, version profile id, root).
    let mut candidates = Vec::new();
    for (root_rank, root) in roots.iter().enumerate() {
        let Ok(entries) = fs::read_dir(root.join("versions")) else {
            continue;
        };
        for entry in entries.flatten() {
            let folder = entry.path();
            if !folder.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let json = folder.join(format!("{id}.json"));
            let Ok(text) = fs::read_to_string(json) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let inherited = value
                .get("inheritsFrom")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let version = if !inherited.is_empty() {
                inherited
            } else {
                let id_from_json = value.get("id").and_then(Value::as_str).unwrap_or(&id);
                id_from_json
                    .split('-')
                    .next()
                    .filter(|s| s.starts_with("1.") && s.contains('.'))
                    .unwrap_or("")
                    .to_owned()
            };
            if !minecraft.is_empty() && version != minecraft {
                continue;
            }
            let mut loader = (String::new(), String::new());
            for library in value["libraries"].as_array().into_iter().flatten() {
                let Some(name) = library["name"].as_str() else {
                    continue;
                };
                for (coordinate, kind) in [
                    ("net.neoforged:neoforge:", "neoforge"),
                    ("net.minecraftforge:forge:", "forge"),
                    ("net.fabricmc:fabric-loader:", "fabric"),
                    ("org.quiltmc:quilt-loader:", "quilt"),
                ] {
                    if let Some(found) = name.strip_prefix(coordinate) {
                        loader = (
                            kind.to_owned(),
                            found.split(':').next().unwrap_or("").to_owned(),
                        );
                        break;
                    }
                }
                if !loader.0.is_empty() {
                    break;
                }
            }
            if loader.0.is_empty() {
                let id_lower = value
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or(&id)
                    .to_ascii_lowercase();
                let kind = if id_lower.contains("neoforge") {
                    "neoforge"
                } else if id_lower.contains("forge") {
                    "forge"
                } else if id_lower.contains("fabric") {
                    "fabric"
                } else if id_lower.contains("quilt") {
                    "quilt"
                } else {
                    ""
                };
                loader.0 = kind.to_owned();
            }
            if !expected_loader.is_empty() && loader.0 != expected_loader {
                continue;
            }
            if !expected_loader_version.is_empty()
                && loader.1 != expected_loader_version
            {
                continue;
            }
            candidates.push((
                root_rank,
                version,
                loader.0,
                loader.1,
                id,
                root.clone(),
            ));
        }
    }

    // A profile-local version folder is authoritative. With Modrinth's shared meta folder,
    // a known game/loader/version must identify exactly one candidate. If the instance metadata
    // does not do that, leave Java fallback disabled rather than launching a different profile.
    let selected = if candidates.is_empty() {
        None
    } else {
        let best_rank = candidates.iter().map(|candidate| candidate.0).min().unwrap();
        candidates.retain(|candidate| candidate.0 == best_rank);
        let has_instance_selector = !minecraft.is_empty()
            || !expected_loader.is_empty()
            || !expected_loader_version.is_empty();
        // Profile-local version metadata belongs to this instance. Shared app metadata does
        // not: without game/loader information from the selected instance, never guess.
        if best_rank > 0 && !has_instance_selector {
            None
        } else if candidates.len() == 1 {
            candidates.pop()
        } else {
            let loader_candidates: Vec<_> = candidates
                .iter()
                .enumerate()
                .filter(|(_, candidate)| !candidate.2.is_empty())
                .map(|(index, _)| index)
                .collect();
            if loader_candidates.len() == 1 {
                Some(candidates.swap_remove(loader_candidates[0]))
            } else {
                None
            }
        }
    };

    let mut result = DetectedVersion {
        minecraft,
        loader: expected_loader,
        loader_version: expected_loader_version,
        ..DetectedVersion::default()
    };
    if let Some((_, version, loader, loader_version, version_id, root)) = selected {
        if result.minecraft.is_empty() {
            result.minecraft = version;
        }
        if result.loader.is_empty() {
            result.loader = loader;
        }
        if result.loader_version.is_empty() {
            result.loader_version = loader_version;
        }
        result.installed = Some(InstalledGame {
            game_dir: game.to_path_buf(),
            minecraft_dir: root,
            version_id,
        });
    }
    result
}

/// Infers the loader family from the metadata files inside installed mod JARs. This is
/// only used to narrow shared version-profile candidates; it never invents a loader version.
fn detect_loader_from_mods(mods: &Path) -> String {
    let Ok(entries) = fs::read_dir(mods) else {
        return String::new();
    };
    let mut counts = BTreeMap::<String, usize>::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("jar")) {
            continue;
        }
        let Ok(file) = fs::File::open(path) else {
            continue;
        };
        let Ok(archive) = zip::ZipArchive::new(file) else {
            continue;
        };
        let loader = if archive
            .file_names()
            .any(|name| name == "META-INF/neoforge.mods.toml")
        {
            "neoforge"
        } else if archive
            .file_names()
            .any(|name| name == "META-INF/mods.toml")
        {
            "forge"
        } else if archive.file_names().any(|name| name == "fabric.mod.json") {
            "fabric"
        } else if archive.file_names().any(|name| name == "quilt.mod.json") {
            "quilt"
        } else {
            continue;
        };
        *counts.entry(loader.to_owned()).or_default() += 1;
    }
    let Some((loader, count)) = counts.iter().max_by_key(|(_, count)| *count) else {
        return String::new();
    };
    // If metadata in the directory disagrees, do not guess which loader is actually used.
    if counts.values().filter(|other| **other == *count).count() != 1 {
        return String::new();
    }
    loader.clone()
}

/// Normalizes the loader names that appear in instance metadata.
fn normalize_loader(loader: &str) -> String {
    let lower = loader.to_ascii_lowercase();
    if lower.contains("neoforge") {
        "neoforge".into()
    } else if lower.contains("forge") {
        "forge".into()
    } else if lower.contains("fabric") {
        "fabric".into()
    } else if lower.contains("quilt") {
        "quilt".into()
    } else if lower == "vanilla" {
        "vanilla".into()
    } else {
        String::new()
    }
}

/// Returns local Java version profiles that match the instance's known game version and loader.
/// When Modrinth App stores the selected profile only in app.db, this list is presented to the
/// player for an explicit choice; the launcher never guesses among shared profiles.
pub fn installed_java_profiles(
    profile: &Path,
    expected_minecraft: &str,
    expected_loader: &str,
) -> Result<Vec<InstalledGame>, String> {
    let game = game_dir(profile)?;
    let mut roots = vec![game.clone()];
    for ancestor in profile.ancestors().skip(1).take(4) {
        let meta = ancestor.join("meta");
        if meta.join("versions").is_dir() && !roots.contains(&meta) {
            roots.push(meta);
        }
    }
    let expected_loader = normalize_loader(expected_loader);
    let mut found = Vec::<(usize, String, InstalledGame)>::new();
    for (rank, root) in roots.iter().enumerate() {
        let Ok(entries) = fs::read_dir(root.join("versions")) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let version_file = entry.path().join(format!("{id}.json"));
            let Ok(text) = fs::read_to_string(version_file) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let game_version = value
                .get("inheritsFrom")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    value
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or(&id)
                        .split('-')
                        .next()
                        .filter(|value| value.starts_with("1.") && value.contains('.'))
                        .unwrap_or("")
                        .to_owned()
                });
            if !expected_minecraft.is_empty() && game_version != expected_minecraft {
                continue;
            }
            let mut loader = String::new();
            for library in value["libraries"].as_array().into_iter().flatten() {
                let Some(name) = library["name"].as_str() else { continue };
                for (coordinate, kind) in [
                    ("net.neoforged:neoforge:", "neoforge"),
                    ("net.minecraftforge:forge:", "forge"),
                    ("net.fabricmc:fabric-loader:", "fabric"),
                    ("org.quiltmc:quilt-loader:", "quilt"),
                ] {
                    if name.starts_with(coordinate) {
                        loader = kind.to_owned();
                        break;
                    }
                }
                if !loader.is_empty() { break; }
            }
            if loader.is_empty() {
                loader = normalize_loader(
                    value.get("id").and_then(Value::as_str).unwrap_or(&id)
                );
            }
            if !expected_loader.is_empty() && loader != expected_loader {
                continue;
            }
            found.push((
                rank,
                id.clone(),
                InstalledGame {
                    game_dir: game.clone(),
                    minecraft_dir: root.clone(),
                    version_id: id,
                },
            ));
        }
    }
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    // Prefer the profile-local copy of a version over the shared one with the same id.
    found.dedup_by(|a, b| a.1 == b.1);
    Ok(found.into_iter().map(|(_, _, profile)| profile).collect())
}

/// Resolve the game root for both mod and resource-pack instance imports.
pub fn game_dir(dir: &Path) -> Result<PathBuf, String> {
    [".minecraft", "minecraft", "."]
        .iter()
        .map(|g| dir.join(g))
        .find(|g| g.join("mods").is_dir() || g.join("resourcepacks").is_dir() || g.join("versions").is_dir())
        .or_else(|| dir.read_dir().is_ok().then(|| dir.to_path_buf()))
        .ok_or_else(|| format!("{}: no game folder", dir.display()))
}

fn count_files(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| {
            let p = e.path();
            if p.is_dir() { count_files(&p) } else { 1 }
        })
        .sum()
}

pub fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::Digest;
    sha1::Sha1::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_an_mrpack_index() {
        let index = json!({"name": "Small", "dependencies": {"minecraft": "1.21.1", "neoforge": "21.1.233"},
            "files": [{"path": "mods/create.jar", "hashes": {"sha1": "ab"}, "env": {"client": "required", "server": "required"},
                "downloads": ["https://cdn.modrinth.com/create.jar"]},
                {"path": "resourcepacks/look.zip", "hashes": {"sha1": "cd"}}]});
        let names = [
            "overrides/config/a.toml",
            "overrides/config/b/c.toml",
            "client-overrides/kubejs/x.js",
            "overrides/",
        ]
        .map(String::from);
        let p = mrpack(&index, &names);
        assert_eq!(
            (
                p.minecraft.as_str(),
                p.loader.as_str(),
                p.loader_version.as_str()
            ),
            ("1.21.1", "neoforge", "21.1.233")
        );
        assert_eq!(p.files.len(), 2);
        assert_eq!(
            (p.files[0].kind(), p.files[0].file_name()),
            ("mods", "create.jar")
        );
        assert_eq!(p.files[0].sha1.as_deref(), Some("ab"));
        assert_eq!(p.files[1].kind(), "resourcepacks");
        assert_eq!(
            p.overrides,
            BTreeMap::from([("config".into(), 2), ("kubejs".into(), 1)])
        );
    }

    #[test]
    fn detects_modrinth_instance_game_and_loader_version() {
        let root = std::env::temp_dir().join(format!(
            "horizon-modrinth-version-{}",
            std::process::id()
        ));
        let versions = root.join("versions/neoforge-21.1.259");
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::create_dir_all(&versions).unwrap();
        fs::write(
            versions.join("neoforge-21.1.259.json"),
            r#"{"id":"neoforge-21.1.259","inheritsFrom":"1.21.1","libraries":[{"name":"net.neoforged:neoforge:21.1.259"}]}"#,
        )
        .unwrap();
        let pack = instance(&root).unwrap();
        assert_eq!(
            (pack.minecraft.as_str(), pack.loader.as_str(), pack.loader_version.as_str()),
            ("1.21.1", "neoforge", "21.1.259")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shared_version_profiles_are_not_guessed_when_ambiguous() {
        let dir = std::env::temp_dir().join(format!(
            "horizon-modrinth-ambiguous-{}",
            std::process::id()
        ));
        let meta = dir.join("meta");
        for (id, library) in [
            ("1.21.1-neoforge-21.1.200", "21.1.200"),
            ("1.21.1-neoforge-21.1.259", "21.1.259"),
        ] {
            let version = meta.join("versions").join(id);
            fs::create_dir_all(&version).unwrap();
            fs::write(
                version.join(format!("{id}.json")),
                format!(
                    r#"{{"id":"{id}","inheritsFrom":"1.21.1","libraries":[{{"name":"net.neoforged:neoforge:{library}"}}]}}"#
                ),
            )
            .unwrap();
        }
        let profile = dir.join("profiles").join("local-profile");
        let game = profile.join(".minecraft");
        fs::create_dir_all(game.join("mods")).unwrap();
        let ambiguous = detect_instance_version(&profile, &game, "", "", "");
        assert!(ambiguous.installed.is_none());

        // The metadata from the selected instance makes the matching shared version unique.
        let selected = detect_instance_version(
            &profile,
            &game,
            "1.21.1",
            "neoforge",
            "21.1.259",
        );
        assert_eq!(
            selected.installed.as_ref().map(|install| install.version_id.as_str()),
            Some("1.21.1-neoforge-21.1.259")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lists_shared_java_profiles_without_selecting_one_automatically() {
        let dir = std::env::temp_dir().join(format!(
            "horizon-modrinth-profiles-{}",
            std::process::id()
        ));
        let meta = dir.join("meta");
        for (id, library) in [
            ("1.21.1-neoforge-21.1.200", "21.1.200"),
            ("1.21.1-neoforge-21.1.259", "21.1.259"),
            ("1.21.1-fabric-0.16.10", "0.16.10"),
        ] {
            let version = meta.join("versions").join(id);
            fs::create_dir_all(&version).unwrap();
            let lib = if id.contains("fabric") {
                format!("net.fabricmc:fabric-loader:{library}")
            } else {
                format!("net.neoforged:neoforge:{library}")
            };
            fs::write(
                version.join(format!("{id}.json")),
                format!(
                    r#"{{"id":"{id}","inheritsFrom":"1.21.1","libraries":[{{"name":"{lib}"}}]}}"#
                ),
            )
            .unwrap();
        }
        let profile = dir.join("profiles/local");
        fs::create_dir_all(profile.join(".minecraft/mods")).unwrap();
        let candidates = installed_java_profiles(&profile, "1.21.1", "neoforge").unwrap();
        assert_eq!(
            candidates.iter().map(|p| p.version_id.as_str()).collect::<Vec<_>>(),
            ["1.21.1-neoforge-21.1.200", "1.21.1-neoforge-21.1.259"]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_a_crash_assistant_mod_list() {
        let list = serde_json::json!({
            "neoforge-21.1.259 (modloader)": {"jarName": "neoforge-21.1.259 (modloader)",
                "modId": "neoforge", "version": "neoforge-21.1.259"},
            "mcw-doors-1.1.2.jar": {"jarName": "mcw-doors-1.1.2.jar", "modId": "mcwdoors",
                "modrinthHash": "0123456789abcdef0123456789abcdef01234567"},
            "sawmill.zip": {"jarName": "sawmill.zip"}
        });
        let pack = modlist(&list).unwrap();
        assert_eq!(
            (
                pack.minecraft.as_str(),
                pack.loader.as_str(),
                pack.loader_version.as_str()
            ),
            ("1.21.1", "neoforge", "21.1.259")
        );
        let paths: Vec<&str> = pack.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["datapacks/sawmill.zip", "mods/mcw-doors-1.1.2.jar"]);
        assert!(pack.files[1].sha1.is_some());
        assert_eq!(pack.files[1].mod_id.as_deref(), Some("mcwdoors"));
    }

    #[test]
    fn reads_a_curseforge_manifest() {
        let manifest = json!({"name": "CF", "overrides": "overrides",
            "minecraft": {"version": "1.21.1", "modLoaders": [{"id": "neoforge-21.1.259", "primary": true}]},
            "files": [{"projectID": 238222, "fileID": 5101366, "required": true}]});
        let p = curseforge(&manifest, &["overrides/kubejs/server_scripts/a.js".into()]);
        assert_eq!(
            (p.loader.as_str(), p.loader_version.as_str()),
            ("neoforge", "21.1.259")
        );
        assert_eq!(p.files[0].curseforge, Some((238222, 5101366)));
        assert_eq!(p.overrides["kubejs"], 1);
    }

    #[test]
    fn a_curseforge_zip_takes_names_from_its_mod_list() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("horizon-cf-zip-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pack.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        let manifest = json!({"name": "Pack", "overrides": "overrides",
            "minecraft": {"version": "1.21.1", "modLoaders": [{"id": "neoforge-21.1.259"}]},
            "files": [{"projectID": 1, "fileID": 2}, {"projectID": 3, "fileID": 4}]});
        zip.start_file("manifest.json", opts).unwrap();
        zip.write_all(manifest.to_string().as_bytes()).unwrap();
        zip.start_file(format!("overrides/{MODLIST}"), opts)
            .unwrap();
        let list = json!({"mcw-doors-1.1.2.jar": {"jarName": "mcw-doors-1.1.2.jar",
            "modId": "mcwdoors", "modrinthHash": "0123456789abcdef0123456789abcdef01234567"}});
        // Crash Assistant writes a byte order mark.
        zip.write_all(format!("\u{feff}{list}").as_bytes()).unwrap();
        zip.finish().unwrap();
        let pack = import(&path).unwrap();
        assert_eq!(
            (pack.format.as_str(), pack.name.as_str()),
            ("curseforge", "Pack")
        );
        assert_eq!(pack.curseforge_files, 2);
        assert_eq!(pack.files.len(), 1);
        assert_eq!(pack.files[0].path, "mods/mcw-doors-1.1.2.jar");
        assert_eq!(pack.overrides["config"], 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
