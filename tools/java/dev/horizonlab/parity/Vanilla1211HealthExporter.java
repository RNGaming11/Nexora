package dev.horizonlab.parity;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.ResourceLocation;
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

    private static JsonObject damageCatalog() {
        var root = new JsonObject();
        root.addProperty("data_version", SharedConstants.getCurrentVersion().getDataVersion().getVersion());

        var types = new JsonArray();
        var names = new ArrayList<ResourceLocation>(BuiltInRegistries.DAMAGE_TYPE.keySet());
        names.sort(Comparator.comparing(ResourceLocation::toString));
        for (var name : names) {
            DamageType type = BuiltInRegistries.DAMAGE_TYPE.getValue(name);
            if (type == null) {
                throw new IllegalStateException("Missing registered damage type " + name);
            }
            var entry = new JsonObject();
            entry.addProperty("id", name.toString());
            entry.addProperty("message_id", type.msgId());
            entry.addProperty("exhaustion", floatBits(type.exhaustion()));
            entry.addProperty("scaling", type.scaling().getSerializedName());
            entry.addProperty("effects", type.effects().getSerializedName());
            entry.addProperty("death_message_type", type.deathMessageType().getSerializedName());
            types.add(entry);
        }
        root.add("types", types);
        return root;
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 1) {
            throw new IllegalArgumentException("Usage: output-directory");
        }
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();

        Path output = Path.of(args[0]);
        Files.createDirectories(output);

        var ids = new JsonObject();
        ids.addProperty("health", dataId(LivingEntity.class, "DATA_HEALTH_ID"));
        ids.addProperty("absorption", dataId(Player.class, "DATA_PLAYER_ABSORPTION_ID"));
        if (ids.get("health").getAsInt() == ids.get("absorption").getAsInt()) {
            throw new IllegalStateException("Player health and absorption data IDs are aliased");
        }

        Files.writeString(output.resolve("player-float-ids.json"), ids.toString());
        Files.writeString(output.resolve("damage-catalog.json"), damageCatalog().toString());
        System.out.printf(
            "HORIZON_HEALTH_RESULT {\"damage_types\":%d,\"health_id\":%d,\"absorption_id\":%d,\"data_version\":%d}%n",
            BuiltInRegistries.DAMAGE_TYPE.size(),
            ids.get("health").getAsInt(),
            ids.get("absorption").getAsInt(),
            SharedConstants.getCurrentVersion().getDataVersion().getVersion()
        );
    }
}
