//! The Rust side of Nexora's Java-mod compatibility protocol.
//!
//! This crate defines the wire contract only. It does not start a JVM, load a mod loader or make
//! Java mods runnable by itself. The worker and engine adapters must be implemented separately.
//! Frames are length-prefixed JSON over the worker's stdin/stdout; diagnostics belong on stderr.
//! The fixed-size limit prevents a worker from asking the engine to allocate an unbounded frame.
#![forbid(unsafe_code)]

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Read, Write};

/// Wire version shared by the Rust engine and the Java worker.
pub const PROTOCOL_VERSION: u16 = 1;
/// Maximum encoded frame size (1 MiB).
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

/// A single request or event on the bridge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame<T> {
    pub version: u16,
    pub id: u64,
    pub payload: T,
}

impl<T> Frame<T> {
    pub fn new(id: u64, payload: T) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            id,
            payload,
        }
    }

    /// Rejects a worker built for a different protocol instead of guessing at message meaning.
    pub fn validate_version(&self) -> Result<(), FrameError> {
        if self.version == PROTOCOL_VERSION {
            Ok(())
        } else {
            Err(FrameError::UnsupportedVersion {
                received: self.version,
                supported: PROTOCOL_VERSION,
            })
        }
    }
}

/// Read one frame. EOF between frames is normal; a truncated header or body is an error.
pub fn read_frame<R, T>(reader: &mut R) -> Result<Option<Frame<T>>, FrameError>
where
    R: Read,
    T: DeserializeOwned,
{
    let mut header = [0_u8; 4];
    match reader.read(&mut header[..1])? {
        0 => return Ok(None),
        1 => {}
        _ => unreachable!("a one-byte read cannot return more than one byte"),
    }
    reader.read_exact(&mut header[1..])?;
    let size = u32::from_be_bytes(header) as usize;
    if size == 0 {
        return Err(FrameError::InvalidLength);
    }
    if size > MAX_FRAME_BYTES {
        return Err(FrameError::FrameTooLarge {
            size,
            maximum: MAX_FRAME_BYTES,
        });
    }

    let mut bytes = vec![0_u8; size];
    reader.read_exact(&mut bytes)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

/// Write one frame with a four-byte big-endian length prefix.
pub fn write_frame<W, T>(writer: &mut W, frame: &Frame<T>) -> Result<(), FrameError>
where
    W: Write,
    T: Serialize,
{
    let bytes = serde_json::to_vec(frame)?;
    if bytes.is_empty() {
        return Err(FrameError::InvalidLength);
    }
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(FrameError::FrameTooLarge {
            size: bytes.len(),
            maximum: MAX_FRAME_BYTES,
        });
    }

    let size = u32::try_from(bytes.len()).map_err(|_| FrameError::FrameTooLarge {
        size: bytes.len(),
        maximum: MAX_FRAME_BYTES,
    })?;
    writer.write_all(&size.to_be_bytes())?;
    writer.write_all(&bytes)?;
    Ok(())
}

/// A loader whose exact version is checked during the worker handshake.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loader {
    pub kind: LoaderKind,
    pub version: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoaderKind {
    NeoForge,
    Forge,
    Fabric,
    Quilt,
}

/// A JAR in the private imported profile. Paths must stay inside its `jars/` directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModJar {
    pub mod_id: String,
    pub version: String,
    pub relative_path: String,
    /// Expected SHA-256, lowercase or uppercase hexadecimal.
    pub sha256: String,
}

/// Validate a mod descriptor before the worker opens the JAR.
pub fn validate_mod_jar(jar: &ModJar) -> Result<(), String> {
    let path = jar.relative_path.as_str();
    if !path.starts_with("jars/")
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || !path.to_ascii_lowercase().ends_with(".jar")
    {
        return Err(format!("unsafe Java mod JAR path: {path:?}"));
    }
    if jar.mod_id.trim().is_empty() || jar.mod_id.len() > 128 {
        return Err("Java mod id is empty or too long".into());
    }
    if jar.sha256.len() != 64 || !jar.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{} has an invalid SHA-256", jar.mod_id));
    }
    Ok(())
}

/// Calls sent by the Rust engine to the Java worker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineMessage {
    Hello {
        engine_build: String,
        minecraft_version: String,
        loader: Loader,
    },
    LoadMods {
        profile_id: String,
        mods: Vec<ModJar>,
    },
    DispatchEvent {
        tick: u64,
        phase: EventPhase,
        event: EventKind,
        data: Value,
    },
    CallResult {
        call_id: u64,
        result: Result<Value, String>,
    },
    Shutdown,
}

/// Messages sent by the Java worker to the Rust engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerMessage {
    Ready {
        worker_version: String,
        java_major: u8,
        loader_version: String,
        capabilities: Vec<Capability>,
    },
    ModLoaded {
        mod_id: String,
        version: String,
    },
    RegisterContent {
        mod_id: String,
        kind: ContentKind,
        resource_id: String,
        definition: Value,
    },
    Subscribe {
        mod_id: String,
        event: EventKind,
        phase: EventPhase,
    },
    CallEngine {
        call_id: u64,
        operation: EngineOperation,
        data: Value,
    },
    Log {
        level: LogLevel,
        message: String,
    },
    Failure {
        mod_id: Option<String>,
        stage: String,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    ModDiscovery,
    CommonLifecycle,
    ContentRegistration,
    RecipeRegistration,
    ServerEvents,
    WorldGeneration,
    ClientRendering,
    GuiScreens,
    Mixins,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentKind {
    Item,
    Block,
    BlockEntity,
    Entity,
    Recipe,
    Fluid,
    Particle,
    Sound,
    CreativeTab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventPhase {
    Client,
    Server,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    ClientStarting,
    ClientStarted,
    ServerStarting,
    ServerStarted,
    PlayerLogin,
    PlayerTick,
    LevelTick,
    BlockBreak,
    BlockPlace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineOperation {
    ReadBlock,
    SetBlock,
    SpawnEntity,
    PlaySound,
    SpawnParticle,
    OpenScreen,
    SendPacket,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    Json(serde_json::Error),
    InvalidLength,
    FrameTooLarge { size: usize, maximum: usize },
    UnsupportedVersion { received: u16, supported: u16 },
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "bridge I/O: {error}"),
            Self::Json(error) => write!(f, "bridge JSON: {error}"),
            Self::InvalidLength => f.write_str("bridge frame has an invalid length"),
            Self::FrameTooLarge { size, maximum } => {
                write!(f, "bridge frame is {size} bytes; maximum is {maximum}")
            }
            Self::UnsupportedVersion {
                received,
                supported,
            } => write!(
                f,
                "bridge protocol {received} is unsupported; this build supports {supported}"
            ),
        }
    }
}

impl std::error::Error for FrameError {}

impl From<io::Error> for FrameError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for FrameError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn loader() -> Loader {
        Loader {
            kind: LoaderKind::NeoForge,
            version: "21.1.200".into(),
        }
    }

    #[test]
    fn frames_round_trip_a_versioned_handshake() {
        let frame = Frame::new(
            7,
            EngineMessage::Hello {
                engine_build: "test-build".into(),
                minecraft_version: "1.21.1".into(),
                loader: loader(),
            },
        );
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &frame).unwrap();
        let decoded: Frame<EngineMessage> = read_frame(&mut Cursor::new(bytes))
            .unwrap()
            .unwrap();
        assert_eq!(decoded, frame);
        decoded.validate_version().unwrap();
    }

    #[test]
    fn eof_between_frames_is_not_an_error() {
        let mut input = Cursor::new(Vec::<u8>::new());
        let decoded: Option<Frame<WorkerMessage>> = read_frame(&mut input).unwrap();
        assert!(decoded.is_none());
    }

    #[test]
    fn oversized_frames_are_rejected_before_body_allocation() {
        let size = (MAX_FRAME_BYTES as u32 + 1).to_be_bytes();
        let mut input = Cursor::new(size);
        let result = read_frame::<_, WorkerMessage>(&mut input);
        assert!(matches!(result, Err(FrameError::FrameTooLarge { .. })));
    }

    #[test]
    fn worker_protocol_versions_must_match_exactly() {
        let mut frame = Frame::new(1, WorkerMessage::Log {
            level: LogLevel::Info,
            message: "ready".into(),
        });
        frame.version = PROTOCOL_VERSION + 1;
        assert!(matches!(
            frame.validate_version(),
            Err(FrameError::UnsupportedVersion { .. })
        ));
    }

    #[test]
    fn mod_jar_paths_and_hashes_are_confined_and_validated() {
        let valid = ModJar {
            mod_id: "example".into(),
            version: "1.0".into(),
            relative_path: "jars/example.jar".into(),
            sha256: "a".repeat(64),
        };
        assert!(validate_mod_jar(&valid).is_ok());
        for path in [
            "../example.jar",
            "jars/../../example.jar",
            "jars\\example.jar",
            "C:/mods/example.jar",
            "jars/example.zip",
        ] {
            let bad = ModJar {
                relative_path: path.into(),
                ..valid.clone()
            };
            assert!(validate_mod_jar(&bad).is_err(), "{path}");
        }
        let bad_hash = ModJar {
            sha256: "abc".into(),
            ..valid
        };
        assert!(validate_mod_jar(&bad_hash).is_err());
    }
}
