# Java mod compatibility in the Rust game

## Goal

Nexora's game engine stays Rust. A converted Java instance must not silently turn into a normal
Minecraft Java launch, and it must not silently throw away the Java mods the player selected.

The target is two execution paths:

1. **Native Rust path.** A mod feature that has a tested native implementation runs as Nexora content
   (`.hmod`) or a native Rust mod (`.hnmod`). This is the preferred path for performance and for
   features that can be represented cleanly by Nexora's engine APIs.
2. **Java compatibility path.** When no native port is available, a compatible Fabric, Quilt, Forge
   or NeoForge mod may run in a JVM compatibility host. The host forwards supported game operations
   to the Rust engine through a versioned bridge. It is not a second playable Java client and it does
   not own the window, renderer, world state or authoritative simulation.

A mod can use both paths only when its manifest explicitly divides its features between them. The
same feature must never be registered twice.

## Important implementation boundary

A Java mod JAR is JVM bytecode, not a Rust plugin. Fabric/Quilt/Forge/NeoForge code links against
Minecraft Java classes, loader APIs, descriptors, events and (often) Mixins. Starting a JVM and
putting a JAR on its classpath is not enough: the expected Minecraft classes and loader contracts
must exist, and their game operations must be backed by Nexora.

The compatibility host therefore needs version-specific Java-facing API classes and loader
adapters. Those classes translate calls into explicit Rust capabilities. Missing capabilities must
produce a clear compatibility result; they must never be replaced with fake success or silently
ignored. Mixins that rewrite arbitrary Minecraft internals need individual compatibility work and
cannot be promised by a generic class loader.

Nexora must not bundle Mojang's game JARs. Version-specific runtime inputs must come from the
player's own installed game files, subject to the applicable licences. The host must also verify
that the selected Java runtime and mod loader match the imported instance.

## Ownership and bridge rules

- The Rust engine owns rendering, input, worlds, entities, registries, ticking, persistence and
  authoritative gameplay.
- The Java host owns JVM class loading, mod-loader lifecycle and Java mod objects.
- Communication uses a versioned, typed message boundary. No raw Rust pointers, JNI object handles
  or JVM references cross into the game engine.
- Java callbacks enter a bounded queue and are serviced at defined engine phases. The bridge must
  define thread ownership, timeouts, ordering, cancellation and error reporting.
- Server-authoritative operations are validated by the Rust engine. A Java mod cannot mutate saved
  world state by bypassing those checks.
- Capabilities are negotiated at startup. A mod that asks for an unavailable capability is shown as
  partial or unsupported, with the missing API named.
- A crash in the compatibility worker must not corrupt the Rust process or its save files. A separate
  process helps isolate crashes, but **does not sandbox untrusted mod code**: Java mods can run code
  with the player's operating-system permissions. The launcher must explain this before enabling
  Java code mods.

## Loader and API rollout

The implementation should be incremental and version-pinned:

1. **Runtime bootstrap:** launch a local JVM worker for one supported Minecraft version; validate the
   Java major, loader version, mod metadata and checksums; report each mod's load result. No game API
   is claimed at this stage.
2. **Common lifecycle and registrations:** load one loader adapter, establish the bridge handshake,
   and support only the callbacks and data registrations that have matching Rust engine capabilities.
3. **Gameplay API:** add behaviour callbacks, items, recipes, interactions, block entities, menus,
   inventories, networking and server events. Each capability needs a Rust-side implementation and
   tests before it is advertised.
4. **Client API:** add input, screens, HUD, tooltips, models, entities and rendering through explicit
   Rust-owned interfaces. Renderer hooks and arbitrary Mixins require separate work.
5. **Loader coverage:** expand from the first tested loader/version to Quilt, Forge and NeoForge
   adapters. Loader support is not the same as supporting every mod built for that loader.
6. **Compatibility harness:** test mods against a reference Java instance and the Rust engine using
   matching inputs and compare registrations, world changes, packets and visible behaviour. Publish
   per-mod and per-feature results.

The first implementation target for this project is **NeoForge 21.1.x on Minecraft 1.21.1**, matching
installed profiles the launcher is importing. This is a target, not a claim of support in the current
build. The JVM bootstrap, NeoForge adapter, Java-facing game API and Rust bridge must each be
implemented and tested in CI before the loader is labelled supported. Loader support is not the same
as supporting every mod built for that loader.

## Import and profile rules

- An imported profile gets its own folder and never modifies the original Modrinth, Prism or
  MultiMC profile.
- Original mod JARs are copied or downloaded into the imported profile's private `jars/` store and
  kept with their expected hashes. A profile must not depend on absolute paths into the source
  launcher after import.
- Only client-side mod files are fetched for the client profile. Server-only files remain metadata;
  missing or inaccessible files are reported.
- Native content ports are generated separately from the original JARs. The original JAR is never
  replaced by a `.hmod` or `.hnmod`.
- For an installed-instance folder import, worlds, options and server lists are copied into the
  Rust profile's own `home/`. Java-only `config/`, `defaultconfigs/`, `kubejs/`, `scripts/`
  and `shaderpacks/` folders are copied into `compatibility-data/`; they are not applied to
  Nexora's active config directories or executed. Archive override preservation is a separate
  import task and must not be assumed from this folder-import behaviour.
- The player's original profile is read-only from Nexora's point of view. Removing a converted
  profile removes only Nexora's copy.

## Status in this branch

**Implemented foundation:** local source-instance mod JARs are copied into the imported profile's
`jars/` directory, and the port step fetches available client-side mod JARs with their published
checksums. For installed-instance folder imports, Java-only config, scripts and shaderpack folders
are copied into `compatibility-data/`, separate from the Rust game's active settings. Supported
data-tier content is still carried into Rust-native content mods. The launcher reports how many
original JARs it retained and states that Java code is not being executed.

The new `horizon-java-bridge` crate now defines the Rust-side protocol contract: versioned
length-prefixed frames, a 1 MiB message limit, typed loader/mod/event/capability messages, and
profile-relative JAR-path plus SHA-256 validation. Its tests cover framing, protocol mismatch,
oversized input and path traversal. This is reusable protocol code, not a running compatibility
host.

**Not implemented:** there is still no JVM worker process, no NeoForge 21.1.x loader adapter, no
Java-facing Minecraft class/API facade, and no Java-to-Rust gameplay implementation. The protocol
crate does not launch Java or execute mod code. Therefore Java code mods, Mixins, Java screens and
Java behaviours do not run in this build. Preserving their JARs and defining the bridge contract are
preparatory steps, not a compatibility claim.

The Rust client's Minecraft-version port is a separate requirement. A mod loader or bridge must not
be advertised for a game version until that version is playable in the Rust client and its matching
bridge APIs have passed tests.
