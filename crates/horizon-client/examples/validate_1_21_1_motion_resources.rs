use std::{env, path::PathBuf, process};

use horizon_client::{
    assets::Assets,
    blocks::BlockFacts,
    motion::MotionResources,
};

fn fail(error: impl std::fmt::Display) -> ! {
    eprintln!("Minecraft 1.21.1 motion resource validation failed: {error}");
    process::exit(1);
}

fn main() {
    let root = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| fail("usage: validate_1_21_1_motion_resources RESOURCES_DIRECTORY"));

    let assets = Assets::load(&root).unwrap_or_else(|error| fail(error));
    let facts = BlockFacts::load(&root, assets.registry)
        .unwrap_or_else(|error| fail(error));
    MotionResources::load_with_facts(&root, &assets, &facts)
        .unwrap_or_else(|error| fail(error));

    println!("Validated Minecraft 1.21.1 movement, climbing, landing, health and fluid resources.");
}
