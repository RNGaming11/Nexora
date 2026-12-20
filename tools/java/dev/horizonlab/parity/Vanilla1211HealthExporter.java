package dev.horizonlab.parity;

import com.google.gson.JsonArray;
import com.google.gson.JsonParser;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Locale;
import java.util.TreeMap;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.damagesource.DamageType;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.player.Player;

/** Exact 1.21.1 damage catalog and synchronized player-float identifiers. */
public final class Vanilla1211HealthExporter {
    private static String floatBits(float value) {
        return String.format(Locale.ROOT, "%08x", Float.floatToIntBits(value));
    }

    private static int dataId(Class<?> owner, String fieldName) throws Exception {
        Field accessorField = owner.getDeclaredField(fieldName);
        accessorField.setAccessible(true);
        Object accessor = accessorField.get(null);

        for (Class<?> type = accessor.getClass(); type != null; type = type.getSuperclass()) {
            try {
                Field id = type.getDeclaredField("id");
                if (id.getType() == int.class) {
                    id.setAccessible(true);
                    return id.getInt(accessor);
                }
            } catch (NoSuchFieldException ignored) {
                // The accessor implementation may inherit its ID field.
            }
        }

        for (String methodName : List.of("id", "getId")) {
            try {
                var method = accessor.getClass().getMethod(methodName);
                if (method.getReturnType() == int.class) {
                    return (int) method.invoke(accessor);
                }
            } catch (NoSuchMethodException ignored) {
                // Try the next mapped accessor name.
            }
        }
        throw new IllegalStateException(
            "Cannot read synchronized-data ID for " + owner.getName() + "." + fieldName
        );
    }

    /*
     * Damage types are data-driven in 1.21.1, not entries in
     * BuiltInRegistries. Decode the official server jar's data resources
     * directly with the same codec vanilla uses when loading the registry.
     */
    private static JsonObject damageCatalog(Path serverGameJar) throws Exception {
        var decoded = new TreeMap<String, DamageType>();
        try (var archive = new ZipFile(serverGameJar.toFile())) {
            var entries = archive.entries();
            while (entries.hasMoreElements()) {
                ZipEntry entry = entries.nextElement();
                String path = entry.getName();
                if (entry.isDirectory() || !path.startsWith("data/") || !path.endsWith(".json")) {
                    continue;
                }
                int marker = path.indexOf("/damage_type/");
                if (marker < 0) {
                    continue;
                }
                String namespace = path.substring("data/".length(), marker);
                String relative = path.substring(marker + "/damage_type/".length(), path.length() - ".json".length());
                // A tag lives at data/<namespace>/tags/damage_type/<path>.json.
                // Only direct registry definitions at data/<namespace>/damage_type/<path>.json
                // belong in this catalog; ignore tag JSON instead of treating "tags"
                // as part of the namespace and aborting preparation.
                if (namespace.contains("/")) {
                    continue;
                }
                if (namespace.isEmpty() || relative.isEmpty()
                    || relative.startsWith("/") || relative.equals("..")
                    || relative.startsWith("../") || relative.contains("/../")) {
                    throw new IllegalStateException("Invalid damage type resource path: " + path);
                }
                String id = namespace + ":" + relative;
                String json;
                try (var input = archive.getInputStream(entry)) {
                    json = new String(input.readAllBytes(), StandardCharsets.UTF_8);
                }
                DamageType type = DamageType.DIRECT_CODEC
                    .parse(JsonOps.INSTANCE, JsonParser.parseString(json))
                    .getOrThrow();
                if (decoded.putIfAbsent(id, type) != null) {
                    throw new IllegalStateException("Duplicate damage type resource: " + id);
                }
            }
        }
        if (decoded.isEmpty()) {
            throw new IllegalStateException("The official 1.21.1 server jar contains no damage type resources");
        }

        var root = new JsonObject();
        root.addProperty("data_version", SharedConstants.getCurrentVersion().getDataVersion().getVersion());
        var types = new JsonArray();
        for (var entry : decoded.entrySet()) {
            DamageType type = entry.getValue();
            var value = new JsonObject();
            value.addProperty("id", entry.getKey());
            value.addProperty("message_id", type.msgId());
            value.addProperty("exhaustion", floatBits(type.exhaustion()));
            value.addProperty("scaling", type.scaling().getSerializedName());
            value.addProperty("effects", type.effects().getSerializedName());
            value.addProperty("death_message_type", type.deathMessageType().getSerializedName());
            types.add(value);
        }
        root.add("types", types);
        return root;
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 2) {
            throw new IllegalArgumentException("Usage: output-directory server-game.jar");
        }
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();

        Path output = Path.of(args[0]);
        Path serverGameJar = Path.of(args[1]);
        if (!Files.isRegularFile(serverGameJar)) {
            throw new IllegalArgumentException("Missing official 1.21.1 server game jar: " + serverGameJar);
        }
        Files.createDirectories(output);

        var ids = new JsonObject();
        ids.addProperty("health", dataId(LivingEntity.class, "DATA_HEALTH_ID"));
        ids.addProperty("absorption", dataId(Player.class, "DATA_PLAYER_ABSORPTION_ID"));
        if (ids.get("health").getAsInt() == ids.get("absorption").getAsInt()) {
            throw new IllegalStateException("Player health and absorption data IDs are aliased");
        }

        JsonObject catalog = damageCatalog(serverGameJar);
        Files.writeString(output.resolve("player-float-ids.json"), ids.toString());
        Files.writeString(output.resolve("damage-catalog.json"), catalog.toString());
        System.out.printf(
            "HORIZON_HEALTH_RESULT {\"damage_types\":%d,\"health_id\":%d,\"absorption_id\":%d,\"data_version\":%d}%n",
            catalog.getAsJsonArray("types").size(),
            ids.get("health").getAsInt(),
            ids.get("absorption").getAsInt(),
            SharedConstants.getCurrentVersion().getDataVersion().getVersion()
        );
    }
}
