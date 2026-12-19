package dev.horizonlab.parity;

import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.lang.reflect.Field;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.StringTag;
import net.minecraft.nbt.Tag;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.BedBlock;
import net.minecraft.world.level.block.FenceGateBlock;
import net.minecraft.world.level.block.state.BlockBehaviour;
import net.minecraft.world.level.block.state.BlockState;

public final class Vanilla1211MovementExporter {
    private static final String[] FIELDS = {"friction", "speedFactor", "jumpFactor"};

    private static Field field(String name) throws ReflectiveOperationException {
        Field result = BlockBehaviour.class.getDeclaredField(name);
        result.setAccessible(true);
        return result;
    }

    private static void write(CompoundTag tag, Path path) throws IOException {
        try (DataOutputStream output = new DataOutputStream(Files.newOutputStream(path))) {
            NbtIo.write(tag, output);
        }
    }

    /**
     * Match Horizon's state-table format: "id"/"properties", not the
     * "Name"/"Properties" keys used by Minecraft 1.21.1's NBT codec.
     */
    private static Tag encodeState(BlockState state) {
        Tag raw = BlockState.CODEC.encodeStart(NbtOps.INSTANCE, state).getOrThrow();
        if (raw instanceof StringTag) return raw;
        if (!(raw instanceof CompoundTag source)) {
            throw new IllegalStateException("Unexpected encoded block state: " + raw);
        }

        Tag rawName = source.get("Name");
        if (!(rawName instanceof StringTag)) rawName = source.get("id");
        if (!(rawName instanceof StringTag name)) {
            throw new IllegalStateException("Encoded block state is missing its name: " + source);
        }

        CompoundTag normalized = new CompoundTag();
        normalized.putString("id", name.getAsString());

        Tag rawProperties = source.get("Properties");
        if (rawProperties == null) rawProperties = source.get("properties");
        if (rawProperties != null) {
            if (!(rawProperties instanceof CompoundTag properties)) {
                throw new IllegalStateException("Encoded block-state properties are not a compound: " + source);
            }
            if (!properties.isEmpty()) normalized.put("properties", properties.copy());
        }
        return normalized;
    }

    private static void export(Path directory) throws Exception {
        var movementFields = new Field[FIELDS.length];
        for (int index = 0; index < FIELDS.length; index++) {
            movementFields[index] = field(FIELDS[index]);
        }

        var states = new ListTag();
        var defaults = new CompoundTag();
        for (var state : Block.BLOCK_STATE_REGISTRY) {
            states.add(encodeState(state));
            if (state == state.getBlock().defaultBlockState()) {
                defaults.putInt(
                    BuiltInRegistries.BLOCK.getKey(state.getBlock()).toString(),
                    Block.getId(state)
                );
            }
        }

        var definitions = new CompoundTag();
        for (var block : BuiltInRegistries.BLOCK) {
            var data = new CompoundTag();
            for (int index = 0; index < movementFields.length; index++) {
                data.putFloat(FIELDS[index], movementFields[index].getFloat(block));
            }
            // BedBlock.updateEntityAfterFallOn reverses vertical velocity at 0.66.
            data.putFloat("bounceRestitution", block instanceof BedBlock ? 0.66F : 0.0F);
            data.putFloat("fallDistanceReduction", 0.0F);
            data.putBoolean("fenceGate", block instanceof FenceGateBlock);
            definitions.put(BuiltInRegistries.BLOCK.getKey(block).toString(), data);
        }

        int dataVersion = SharedConstants.getCurrentVersion().getDataVersion().getVersion();
        var registry = new CompoundTag();
        registry.putInt("DataVersion", dataVersion);
        registry.put("states", states.copy());
        registry.put("defaults", defaults);

        var movement = new CompoundTag();
        movement.putInt("DataVersion", dataVersion);
        movement.put("states", states);
        movement.put("blocks", definitions);

        write(registry, directory.resolve("block-registry.nbt"));
        write(movement, directory.resolve("movement-properties.nbt"));
        System.out.printf(
            "HORIZON_MOVEMENT_RESULT {\"states\":%d,\"blocks\":%d,\"data_version\":%d}%n",
            Block.BLOCK_STATE_REGISTRY.size(),
            BuiltInRegistries.BLOCK.size(),
            dataVersion
        );
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path directory = Path.of(args[0]);
        Files.createDirectories(directory);
        export(directory);
    }
}
