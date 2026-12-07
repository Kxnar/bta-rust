// Headless BTA 8.0.1 registry/model exporter for bta-rust.
//
// This file is original bta-rust code. It is compiled at prepare time against the
// user's own locally installed `bta-client-v8.0.1-client.jar` and only *queries* the
// running game registries; no game code or data is embedded here.
//
// Usage: java -Djava.awt.headless=true -cp <bta.jar>:<build> BtaExporter <tempGameDir> <out.json>
//
// The output JSON matches `bta_core::registry::RegistryBundle` field-for-field.
// A sidecar `item_render_hints.json` (item id -> {render_3d, full_bright, is_block}) is
// written next to it from `ItemModelDispatcher`.

import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import com.mojang.nbt.NbtIo;
import com.mojang.nbt.tags.CompoundTag;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.Writer;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.lang.reflect.Proxy;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.IdentityHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.TreeMap;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.achievements.data.AchievementPage;
import net.minecraft.client.gui.achievements.data.AchievementPageRegistry;
import net.minecraft.client.gui.achievements.data.AchievementPages;
import net.minecraft.client.render.block.color.BlockColor;
import net.minecraft.client.render.block.color.BlockColorCustom;
import net.minecraft.client.render.block.color.BlockColorDispatcher;
import net.minecraft.client.render.block.model.BlockModel;
import net.minecraft.client.render.block.model.BlockModelDispatcher;
import net.minecraft.client.render.block.model.generic.BlockModelGeneric;
import net.minecraft.client.render.item.model.ItemModel;
import net.minecraft.client.render.item.model.ItemModelBlock;
import net.minecraft.client.render.item.model.ItemModelDispatcher;
import net.minecraft.client.render.item.model.ItemModelStandard;
import net.minecraft.client.render.texture.stitcher.IconCoordinate;
import net.minecraft.client.render.texture.stitcher.TextureRegistry;
import net.minecraft.client.render.window.GameWindow;
import net.minecraft.client.world.chunk.provider.ChunkProviderClient;
import net.minecraft.core.WeightedRandomLootObject;
import net.minecraft.core.achievement.Achievement;
import net.minecraft.core.achievement.Achievements;
import net.minecraft.core.achievement.stat.Stat;
import net.minecraft.core.achievement.stat.StatItem;
import net.minecraft.core.achievement.stat.StatList;
import net.minecraft.core.achievement.stat.StatMob;
import net.minecraft.core.block.Block;
import net.minecraft.core.block.BlockLogicFire;
import net.minecraft.core.block.Blocks;
import net.minecraft.core.block.material.Material;
import net.minecraft.core.block.material.MaterialColor;
import net.minecraft.core.block.material.Materials;
import net.minecraft.core.block.tag.BlockTags;
import net.minecraft.client.render.colorizer.Colorizers;
import net.minecraft.core.crafting.LookupFuelFurnace;
import net.minecraft.core.data.registry.recipe.RecipeEntryBase;
import net.minecraft.core.data.registry.recipe.RecipeGroup;
import net.minecraft.core.data.registry.recipe.RecipeSymbol;
import net.minecraft.core.data.registry.recipe.entry.RecipeEntryBlastFurnace;
import net.minecraft.core.data.registry.recipe.entry.RecipeEntryTrommel;
import net.minecraft.core.data.DataLoader;
import net.minecraft.core.data.registry.Registries;
import net.minecraft.core.data.registry.Registry;
import net.minecraft.core.data.tag.Tag;
import net.minecraft.core.entity.Entity;
import net.minecraft.core.entity.EntityDispatcher;
import net.minecraft.core.entity.Mob;
import net.minecraft.core.entity.animal.MobWolf;
import net.minecraft.core.entity.factories.EntityDontUseFactory;
import net.minecraft.core.entity.monster.MobZombiePig;
import net.minecraft.core.entity.player.Player;
import net.minecraft.core.enums.MobCategory;
import net.minecraft.core.item.Item;
import net.minecraft.core.item.ItemArmor;
import net.minecraft.core.item.ItemFood;
import net.minecraft.core.item.ItemStack;
import net.minecraft.core.item.Items;
import net.minecraft.core.lang.I18n;
import net.minecraft.core.player.inventory.menu.MenuInventoryCreative;
import org.useless.dragonfly.DisplayPos;
import net.minecraft.core.item.block.ItemBlock;
import net.minecraft.core.item.material.ToolMaterial;
import net.minecraft.core.item.tool.ItemTool;
import net.minecraft.core.item.tool.ItemToolPickaxe;
import net.minecraft.core.net.command.TextFormatting;
import net.minecraft.core.sound.BlockSound;
import net.minecraft.core.util.helper.Side;
import net.minecraft.core.world.Dimension;
import net.minecraft.core.world.World;
import net.minecraft.core.world.biome.Biome;
import net.minecraft.core.world.biome.SurfaceProperties;
import net.minecraft.core.world.chunk.provider.ChunkProvider;
import net.minecraft.core.world.config.season.SeasonConfig;
import net.minecraft.core.world.config.season.SeasonConfigCycle;
import net.minecraft.core.world.config.season.SeasonConfigSingle;
import net.minecraft.core.world.save.LevelData;
import net.minecraft.core.world.save.LevelStorage;
import net.minecraft.core.world.save.LevelStorageDummy;
import net.minecraft.core.world.season.Season;
import net.minecraft.core.world.settings.WorldConfiguration;
import net.minecraft.core.world.type.WorldType;
import net.minecraft.core.world.type.WorldTypeGroups;
import net.minecraft.core.world.type.tag.WorldTypeTags;
import net.minecraft.core.world.weather.Weather;
import net.minecraft.core.world.weather.Weathers;
import org.joml.primitives.AABBdc;
import org.useless.dragonfly.data.block.mojang.BlockModelMojangData;
import org.useless.dragonfly.data.block.mojang.CompiledBlockModelMojangData;
import org.useless.dragonfly.models.block.StaticBlockModel;
import org.useless.dragonfly.models.block.mojang.StaticBlockModelMojang;

public final class BtaExporter {
    /** Face order shared with bta-core: down, up, north, south, west, east. */
    private static final Side[] FACE_ORDER = {Side.BOTTOM, Side.TOP, Side.NORTH, Side.SOUTH, Side.WEST, Side.EAST};
    private static final String[] RECIPE_FILES = {"blast_furnace", "furnace", "trommel", "workbench"};

    private static final Map<Material, String> MATERIAL_NAMES = new IdentityHashMap<>();
    private static final List<String> warnings = new ArrayList<>();

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Exception | LinkageError e) {
            e.printStackTrace();
            System.exit(1);
        }
        // The client spawns non-daemon threads; exit explicitly.
        System.exit(0);
    }

    private static void run(String[] args) throws Exception {
        if (args.length < 2) {
            System.err.println("usage: BtaExporter <tempGameDir> <out.json>");
            System.exit(2);
        }
        File gameDir = new File(args[0]);
        File outFile = new File(args[1]);
        gameDir.mkdirs();
        long t0 = System.nanoTime();

        // 1. Core registries.
        Blocks.init();
        Items.init();
        Dimension.init();
        EntityDispatcher.init();
        new Registries();
        for (String r : RECIPE_FILES) {
            DataLoader.loadRecipesFromFile("/recipes/" + r + ".json");
        }
        StatList.init();
        indexMaterialNames();
        Map<String, ToolMaterial> toolMaterials = toolMaterials();
        int[] flameChance = staticIntArray(BlockLogicFire.class, "flameChance");
        int[] burnChance = staticIntArray(BlockLogicFire.class, "burnChance");
        phase("registries", t0);

        // 2. Headless client for texture + model dispatchers.
        GameWindow window = (GameWindow) Proxy.newProxyInstance(
            GameWindow.class.getClassLoader(), new Class<?>[]{GameWindow.class}, (proxy, method, a) -> {
                Class<?> r = method.getReturnType();
                if (r == boolean.class) return false;
                if (r == int.class) return method.getName().contains("Height") ? 480 : 854;
                if (r == long.class) return 0L;
                if (r == float.class) return 0f;
                if (r == double.class) return 0d;
                return null;
            });
        Minecraft mc = new Minecraft(gameDir, window);
        TextureRegistry.init();
        try {
            // Colorizers must exist before BlockColorDispatcher binds BlockColorCustom instances.
            Colorizers.registerColorizers();
        } catch (Throwable t) {
            warn("Colorizers.registerColorizers failed: " + t);
        }
        phase("client+textures", t0);
        BlockModelDispatcher blockModels = BlockModelDispatcher.getInstance();
        ItemModelDispatcher itemModels = ItemModelDispatcher.getInstance();
        BlockColorDispatcher blockColors = null;
        try {
            blockColors = BlockColorDispatcher.getInstance();
        } catch (Throwable t) {
            warn("BlockColorDispatcher unavailable: " + t);
        }

        // 3. Export.
        JsonObject bundle = new JsonObject();
        JsonArray blocks = new JsonArray();
        JsonArray bindings = new JsonArray();
        JsonObject blockProperties = new JsonObject();
        List<Block<?>> registeredBlocks = new ArrayList<>();
        for (int id = 0; id <= Blocks.highestBlockId; id++) {
            Block<?> b = Blocks.getBlock(id);
            // Unregistered ids fall back to air; only export each real block once.
            if (b == null || b.id() != id) continue;
            registeredBlocks.add(b);
            BlockModel<?> model = null;
            try {
                model = blockModels.getDispatch(b);
            } catch (Throwable t) {
                warn("no model for " + b + ": " + t);
            }
            blocks.add(exportBlock(b, model, blockColors));
            blockProperties.add(Integer.toString(id), exportBlockProperties(
                b, flameChance[id], burnChance[id], toolMaterials));
            bindings.add(exportBlockModel(b, model));
        }
        bundle.add("blocks", blocks);
        bundle.add("block_properties", blockProperties);
        phase("blocks", t0);

        I18n.initialize("en_US");
        JsonObject subtypeKeys = new JsonObject();
        JsonArray items = new JsonArray();
        JsonArray itemBindings = new JsonArray();
        JsonObject renderHints = new JsonObject();
        JsonObject itemProperties = new JsonObject();
        for (int id = 0; id <= Item.highestItemId && id < Item.itemsList.length; id++) {
            Item it = Item.itemsList[id];
            if (it == null) continue;
            JsonObject hint = exportItemRenderHint(it, itemModels);
            exportItem(it, itemModels, items, itemBindings, hint);
            subtypeKeys.add(Integer.toString(id), exportSubtypeNames(it));
            itemProperties.add(Integer.toString(id), exportItemProperties(it, registeredBlocks, toolMaterials));
            renderHints.add(Integer.toString(it.id), hint);
        }
        bundle.add("items", items);
        bundle.add("creative_catalog", exportCreativeCatalog(itemModels));
        bundle.add("subtype_keys", subtypeKeys);
        bundle.add("item_properties", itemProperties);
        bundle.add("biomes", exportBiomes());
        exportRecipes(bundle);
        bundle.add("item_groups", exportItemGroups());
        bundle.add("block_models", bindings);
        bundle.add("item_models", itemBindings);
        bundle.add("world_types", exportWorldTypes());
        bundle.add("achievements", exportAchievements());
        bundle.add("stats", exportStats());
        bundle.add("entities", exportEntities());
        phase("rest", t0);

        Gson gson = new GsonBuilder().disableHtmlEscaping().serializeNulls().create();
        // Sidecar first: the registry JSON appearing signals a finished export.
        File parent = outFile.getAbsoluteFile().getParentFile();
        writeJson(gson, renderHints, new File(parent, "item_render_hints.json"));
        writeJson(gson, bundle, outFile);
        long ms = (System.nanoTime() - t0) / 1_000_000L;
        File warnFile = new File(outFile.getPath() + ".warnings.txt");
        Files.write(warnFile.toPath(), warnings, StandardCharsets.UTF_8);
        System.err.println("BtaExporter: blocks=" + blocks.size() + " items=" + items.size()
            + " warnings=" + warnings.size() + " in " + ms + "ms");
    }

    // ------------------------------------------------------------------ blocks

    private static JsonObject exportBlock(Block<?> b, BlockModel<?> model, BlockColorDispatcher colors) {
        JsonObject o = new JsonObject();
        o.addProperty("id", b.id());
        o.addProperty("namespace_id", str(b.namespaceId()));
        o.addProperty("translation_key", nz(safe(() -> b.getKey()), ""));
        o.addProperty("hardness", fin(b.getHardness()));
        o.addProperty("blast_resistance", fin(b.blastResistance));
        o.addProperty("light_block", clampU8(safe(() -> b.lightBlock(), 0)));
        o.addProperty("light_emission", clampU8(safe(() -> b.lightEmission(), 0)));
        Material mat = safe(() -> b.getMaterial());
        o.addProperty("material", mat == null ? "unknown" : MATERIAL_NAMES.getOrDefault(mat, "unknown"));
        o.addProperty("material_color", Integer.toUnsignedLong(materialColor(b)));
        o.addProperty("is_solid_render", safe(() -> b.isSolidRender(), false));
        o.addProperty("is_cube_shaped", safe(() -> b.isCubeShaped(), false));
        o.addProperty("is_collidable", safe(() -> b.isCollidable(), false));
        o.addProperty("is_translucent", safe(() -> b.translucent(), false));
        o.addProperty("is_liquid", mat != null && safe(mat::isLiquid, false));
        o.addProperty("is_replaceable", mat != null && safe(mat::isReplaceable, false));
        o.addProperty("friction", fin(b.friction));
        o.addProperty("render_layer", renderLayer(model));
        JsonArray bounds = new JsonArray();
        AABBdc bb = safe(() -> b.getBounds());
        if (bb != null) {
            bounds.add((float) bb.minX()); bounds.add((float) bb.minY()); bounds.add((float) bb.minZ());
            bounds.add((float) bb.maxX()); bounds.add((float) bb.maxY()); bounds.add((float) bb.maxZ());
        } else {
            for (int i = 0; i < 6; i++) bounds.add(i < 3 ? 0f : 1f);
        }
        o.add("bounds", bounds);
        String particle = null;
        if (model != null) {
            final BlockModel<?> m = model;
            particle = iconName(safe(() -> m.getParticleTexture(Side.NONE, 0)));
            if (particle == null) particle = iconName(safe(() -> m.getParticleTexture(Side.TOP, 0)));
        }
        addNullable(o, "particle_texture", particle);
        o.addProperty("tint_source", tintSource(b, colors));
        return o;
    }

    private static JsonObject exportBlockProperties(Block<?> b, int flameChance, int burnChance,
            Map<String, ToolMaterial> materials) {
        JsonObject o = new JsonObject();
        o.addProperty("blast_resistance", fin(b.blastResistance));
        o.addProperty("flammability", flameChance);
        o.addProperty("burn_chance", burnChance);
        o.addProperty("slipperiness", fin(b.friction));
        o.addProperty("is_solid", b.getMaterial().isSolid());
        o.addProperty("blocks_motion", b.getMaterial().blocksMotion());
        Integer level = ItemToolPickaxe.miningLevels.get(b);
        o.addProperty("mining_level", level);
        // Several materials can share a level. The least efficient one names the tier.
        String tier = level == null ? null : materials.entrySet().stream()
            .filter(e -> e.getValue().getMiningLevel() == level)
            .min(Comparator.comparingDouble(e -> e.getValue().getEfficiency(false)))
            .map(Map.Entry::getKey).orElse(null);
        addNullable(o, "tool_tier", tier);
        JsonArray tags = new JsonArray();
        for (Tag<Block<?>> tag : BlockTags.TAG_LIST) {
            if (b.hasTag(tag)) tags.add(tag.getName().toUpperCase(Locale.ROOT));
        }
        o.add("tags", tags);
        BlockSound sound = b.getSound();
        addNullable(o, "step_sound", sound == null ? null : sound.getStepSoundName());
        return o;
    }

    private static int materialColor(Block<?> b) {
        try {
            MaterialColor mc = b.getMaterialColor();
            if (mc == null) return 0;
            return MaterialColor.getColorFromIndex(mc.id);
        } catch (Throwable t) {
            return 0;
        }
    }

    private static String tintSource(Block<?> b, BlockColorDispatcher colors) {
        if (colors == null) return "none";
        BlockColor c;
        try {
            c = colors.getDispatch(b);
        } catch (Throwable t) {
            return "none";
        }
        if (c == null) return "none";
        String cls = c.getClass().getSimpleName();
        if (c instanceof BlockColorCustom) {
            Object cz = ((BlockColorCustom) c).colorizer;
            String name = null;
            if (cz != null) {
                try {
                    name = (String) cz.getClass().getField("name").get(cz);
                } catch (Throwable ignored) {
                }
            }
            if (name != null) {
                switch (name) {
                    case "oak": return "foliage";
                    case "grass": return "grass";
                    default: return name;
                }
            }
            if (cls.contains("TallGrass")) return "grass";
            if (cls.contains("Leaves")) return "foliage";
        }
        if (cls.equals("BlockColorDefault")) return "none";
        if (cls.contains("Water")) return "water";
        if (cls.contains("Redstone")) return "redstone";
        // e.g. BlockColorConduit -> "conduit", BlockColorPortal -> "portal".
        return cls.replace("BlockColor", "").toLowerCase();
    }

    private static int renderLayer(BlockModel<?> model) {
        if (model == null) return 0;
        return clampU8(safe(model::renderLayer, 0));
    }

    // ------------------------------------------------------------ block models

    private static JsonObject exportBlockModel(Block<?> b, BlockModel<?> model) {
        JsonObject o = new JsonObject();
        o.addProperty("block_id", b.id());
        o.addProperty("model_class", model == null ? "none" : model.getClass().getName());
        o.addProperty("render_layer", renderLayer(model));
        String[] base = sideTextures(model, 0);
        o.add("side_textures", toArray(base));
        String json0 = jsonModel(model, 0);
        addNullable(o, "json_model", json0);

        JsonObject variants = new JsonObject();
        int metaCount = model != null && model.getClass().getSimpleName().contains("Painted") ? 256 : 16;
        String[][] textures = new String[metaCount][];
        String[] models = new String[metaCount];
        textures[0] = base;
        models[0] = json0;
        for (int meta = 1; meta < metaCount; meta++) {
            textures[meta] = sideTextures(model, meta);
            models[meta] = jsonModel(model, meta);
        }
        // Keep just the bits that change the dispatcher result. For example, a
        // painted stair uses the high nibble, and a slab also uses two shape bits.
        int mask = 0;
        for (int bit = 1; bit < metaCount; bit <<= 1) {
            for (int meta = 0; meta < metaCount; meta++) {
                int other = meta ^ bit;
                if (!Objects.equals(models[meta], models[other]) ||
                    !java.util.Arrays.equals(textures[meta], textures[other])) {
                    mask |= bit;
                    break;
                }
            }
        }
        o.addProperty("meta_mask", mask);
        for (int meta = 1; meta < metaCount; meta++) {
            if ((meta & mask) != meta) continue;
            if (Objects.equals(models[meta], json0) && java.util.Arrays.equals(textures[meta], base)) continue;
            JsonObject v = new JsonObject();
            addNullable(v, "json_model", models[meta]);
            v.add("side_textures", toArray(textures[meta]));
            v.addProperty("rot_x", 0);
            v.addProperty("rot_y", 0);
            variants.add(Integer.toString(meta), v);
        }
        o.add("meta_variants", variants);
        o.addProperty("archetype", archetype(b, model, json0));
        return o;
    }

    private static String[] sideTextures(BlockModel<?> model, int meta) {
        String[] out = new String[6];
        if (model == null) return out;
        Method faceTex = null;
        try {
            faceTex = model.getClass().getMethod("getBlockTextureFromSideAndMetadata", Side.class, int.class);
        } catch (NoSuchMethodException ignored) {
        }
        for (int i = 0; i < 6; i++) {
            Side s = FACE_ORDER[i];
            IconCoordinate ic = null;
            if (faceTex != null) {
                try {
                    ic = (IconCoordinate) faceTex.invoke(model, s, meta);
                } catch (Throwable ignored) {
                }
            }
            if (ic == null) {
                final BlockModel<?> m = model;
                ic = safe(() -> m.getParticleTexture(s, meta));
            }
            out[i] = iconName(ic);
        }
        return out;
    }

    /** Linked Dragonfly/Mojang JSON model id for a block model at a metadata value. */
    private static String jsonModel(BlockModel<?> model, int meta) {
        if (!(model instanceof BlockModelGeneric)) return null;
        BlockModelGeneric<?> g = (BlockModelGeneric<?>) model;
        StaticBlockModel sm = safe(() -> g.getModelFromData(meta));
        if (sm == null) sm = g.staticModel;
        return staticModelId(sm);
    }

    private static String staticModelId(StaticBlockModel sm) {
        if (!(sm instanceof StaticBlockModelMojang)) return null;
        try {
            Field f = StaticBlockModelMojang.class.getDeclaredField("compiled");
            f.setAccessible(true);
            CompiledBlockModelMojangData c = (CompiledBlockModelMojangData) f.get(sm);
            if (c == null || c.data == null) return null;
            return str(c.data.modelId());
        } catch (Throwable t) {
            return null;
        }
    }

    private static String archetype(Block<?> b, BlockModel<?> model, String json) {
        if (model == null) return "custom";
        String cls = model.getClass().getSimpleName();
        if (cls.contains("Fluid")) return "fluid";
        if (cls.contains("Stairs")) return "stairs";
        if (cls.contains("Slab")) return "slab";
        if (cls.contains("Torch")) return "torch";
        if (cls.contains("TrapDoor") || cls.contains("Trapdoor")) return "trapdoor";
        if (cls.contains("Door")) return "door";
        if (cls.contains("Fence")) return "fence";
        if (cls.contains("Rail")) return "rail";
        if (cls.contains("Fire")) return "fire";
        if (cls.contains("WireRedstone")) return "wire";
        if (cls.contains("Layer")) return "layer";
        if (cls.contains("CrossedSquares")) return "cross";
        if (cls.equals("BlockModelEmpty")) return "empty";
        if (json != null) {
            Set<String> chain = parentChain(json);
            if (chain.contains("minecraft:block/cross") || chain.contains("minecraft:block/tinted_cross")) return "cross";
            if (chain.contains("minecraft:block/stairs")) return "stairs";
            if (chain.contains("minecraft:block/cube") && safe(() -> b.isCubeShaped(), false)) return "cube";
        }
        if (safe(() -> b.isCubeShaped(), false)) return "cube";
        return "custom";
    }

    private static Set<String> parentChain(String modelId) {
        Set<String> seen = new LinkedHashSet<>();
        String cur = normalizeId(modelId);
        while (cur != null && seen.add(cur) && seen.size() < 32) {
            JsonObject obj = readModelJson(cur);
            if (obj == null || !obj.has("parent")) break;
            cur = normalizeId(obj.get("parent").getAsString());
        }
        return seen;
    }

    private static JsonObject readModelJson(String id) {
        int colon = id.indexOf(':');
        String ns = colon < 0 ? "minecraft" : id.substring(0, colon);
        String path = colon < 0 ? id : id.substring(colon + 1);
        String res = "/assets/" + ns + "/models/" + path + ".json";
        try (InputStream in = BtaExporter.class.getResourceAsStream(res)) {
            if (in == null) return null;
            return JsonParser.parseReader(new InputStreamReader(in, StandardCharsets.UTF_8)).getAsJsonObject();
        } catch (Throwable t) {
            return null;
        }
    }

    private static String normalizeId(String id) {
        if (id == null) return null;
        return id.contains(":") ? id : "minecraft:" + id;
    }

    // ------------------------------------------------------------------- items

    private static void exportItem(Item it, ItemModelDispatcher models, JsonArray items, JsonArray bindings, JsonObject hint) {
        JsonObject o = new JsonObject();
        o.addProperty("id", it.id);
        o.addProperty("namespace_id", str(it.namespaceID));
        o.addProperty("translation_key", nz(safe(it::getKey), ""));
        ItemStack stack = safe(() -> new ItemStack(it));
        int maxStack = 64;
        if (stack != null) maxStack = safe(() -> it.getItemStackLimit(stack), 64);
        o.addProperty("max_stack_size", Math.max(0, Math.min(65535, maxStack)));
        o.addProperty("max_damage", Math.max(0, Math.min(65535, safe(it::getMaxDamage, 0))));
        o.addProperty("has_subtypes", safe(it::getHasSubtypes, false));
        boolean isBlock = it instanceof ItemBlock;
        o.addProperty("is_block_item", isBlock);
        if (isBlock) {
            Block<?> blk = safe(() -> ((ItemBlock<?>) it).getBlock());
            if (blk != null) o.addProperty("block_id", blk.id());
            else o.add("block_id", JsonNull.INSTANCE);
        } else {
            o.add("block_id", JsonNull.INSTANCE);
        }
        String icon = null;
        boolean blockModel = false;
        if (stack != null) {
            ItemModel m = safe(() -> models.getDispatch(stack));
            if (m != null) {
                blockModel = m.getClass().getSimpleName().contains("Block");
                icon = iconName(safe(() -> m.getIcon(null, stack)));
            }
        }
        addNullable(o, "icon_texture", icon);
        items.add(o);

        JsonObject b = new JsonObject();
        b.addProperty("item_id", it.id);
        addNullable(b, "icon_texture", icon);
        b.addProperty("is_block_model", blockModel);
        b.add("should_render_3d", hint.get("render_3d"));
        b.add("model_class", hint.get("model"));
        ItemModel model = stack == null ? null : models.getDispatch(stack);
        DisplayPos pos = model instanceof ItemModelStandard ? ((ItemModelStandard) model).getDisplayPos(DisplayPos.GUI) : null;
        if (pos != null) {
            JsonObject transform = new JsonObject();
            transform.add("translation", vector(pos.tx, pos.ty, pos.tz));
            transform.add("rotation", vector(pos.rx, pos.ry, pos.rz));
            transform.add("scale", vector(pos.sx, pos.sy, pos.sz));
            b.add("gui_transform", transform);
        }
        bindings.add(b);
    }

    private static JsonArray vector(float x, float y, float z) {
        JsonArray a = new JsonArray();
        a.add(x);
        a.add(y);
        a.add(z);
        return a;
    }

    private static JsonObject stackName(String key) {
        JsonObject o = new JsonObject();
        o.addProperty("item_key", key);
        o.addProperty("display_name", I18n.getInstance().translateKey(key + ".name"));
        return o;
    }

    private static JsonArray exportCreativeCatalog(ItemModelDispatcher models) throws Exception {
        JsonArray slots = new JsonArray();
        for (ItemStack stack : MenuInventoryCreative.creativeContents) {
            if (stack == null) {
                slots.add(JsonNull.INSTANCE);
                continue;
            }
            JsonObject o = stackName(stack.getItemKey());
            o.addProperty("id", stack.itemID);
            o.addProperty("count", stack.stackSize);
            o.addProperty("meta", stack.getMetadata());
            ItemModel model = models.getDispatch(stack);
            addNullable(o, "icon_texture", iconName(safe(() -> model.getIcon(null, stack))));
            JsonArray nbt = new JsonArray();
            CompoundTag data = stack.getData();
            if (data != null && !data.getValues().isEmpty()) {
                ByteArrayOutputStream bytes = new ByteArrayOutputStream();
                NbtIo.write(data, new DataOutputStream(bytes));
                for (byte b : bytes.toByteArray()) nbt.add(Byte.toUnsignedInt(b));
            }
            o.add("nbt", nbt);
            slots.add(o);
        }
        return slots;
    }

    private static JsonObject exportSubtypeNames(Item item) {
        // Probe both nibbles, including orientation bits on painted stairs and slabs.
        ItemStack probe = new ItemStack(item);
        String[] keys = new String[256];
        for (int meta = 0; meta < keys.length; meta++) {
            probe.setMetadata(meta);
            keys[meta] = probe.getItemKey();
        }
        int mask = -1;
        // Unlike the dye families, coal checks for exact equality with metadata 1.
        if (!(item instanceof net.minecraft.core.item.ItemCoal)) {
            for (int candidate : new int[]{0, 15, 240, 255}) {
                boolean matches = true;
                for (int i = 0; i < keys.length; i++) {
                    if (!keys[i].equals(keys[i & candidate])) {
                        matches = false;
                        break;
                    }
                }
                if (matches) {
                    mask = candidate;
                    break;
                }
            }
        }
        JsonObject names = new JsonObject();
        names.addProperty("meta_mask", mask);
        names.add("default", stackName(keys[0]));
        JsonObject variants = new JsonObject();
        for (int meta = 1; meta < keys.length; meta++) {
            if ((meta & mask) == meta && !keys[meta].equals(keys[0])) {
                variants.add(Integer.toString(meta), stackName(keys[meta]));
            }
        }
        names.add("variants", variants);
        return names;
    }

    private static JsonObject exportItemProperties(Item item, List<Block<?>> blocks,
            Map<String, ToolMaterial> materials) {
        JsonObject o = new JsonObject();
        ItemStack stack = item.getDefaultStack();
        o.addProperty("max_damage", item.getMaxDamage());
        // Swords carry their own ToolMaterial field rather than inheriting ItemTool.
        Object material = item instanceof ItemTool ? ((ItemTool) item).getMaterial()
            : fieldValue(item, "material");
        String toolMaterial = materials.entrySet().stream()
            .filter(e -> e.getValue() == material)
            .map(Map.Entry::getKey).findFirst().orElse(null);
        addNullable(o, "tool_material", toolMaterial);
        float speed = 1f;
        for (Block<?> b : blocks) {
            speed = Math.max(speed, item.getStrVsBlock(stack, b));
        }
        o.addProperty("mining_speed", fin(speed));
        o.addProperty("attack_damage", item.getDamageVsEntity(stack, null));
        ItemArmor<?> armor = item instanceof ItemArmor ? (ItemArmor<?>) item : null;
        addNullable(o, "armor_material", armor == null ? null : armor.getArmorMaterial().identifier.toString());
        o.addProperty("armor_slot", armor == null ? null : armor.getArmorShape().getSlotIndex());
        ItemFood food = item instanceof ItemFood ? (ItemFood) item : null;
        o.addProperty("heal_amount", food == null ? 0 : food.getHealAmount(stack));
        o.addProperty("ticks_per_heal", food == null ? 0 : food.getTicksPerHeal(stack));
        o.addProperty("fuel_ticks", LookupFuelFurnace.instance.getFuelYield(stack));
        return o;
    }

    /**
     * Render hints straight from the dispatched {@link ItemModel}: an {@link ItemModelBlock}
     * renders 3D iff its block model's {@code shouldItemRender3d()}; full-bright comes from
     * {@code ItemModelStandard.itemfullBright}.
     */
    private static JsonObject exportItemRenderHint(Item it, ItemModelDispatcher models) {
        JsonObject o = new JsonObject();
        o.addProperty("namespace_id", str(it.namespaceID));
        ItemStack stack = safe(() -> new ItemStack(it));
        ItemModel m = stack == null ? null : safe(() -> models.getDispatch(stack));
        boolean isBlock = m instanceof ItemModelBlock;
        boolean render3d = false;
        if (isBlock) {
            Object bm = fieldValue(m, "blockModel");
            if (bm instanceof BlockModel) {
                render3d = safe(() -> ((BlockModel<?>) bm).shouldItemRender3d(), false);
            } else {
                warn("ItemModelBlock without blockModel for " + it.namespaceID);
            }
        }
        boolean fullBright = false;
        if (m instanceof ItemModelStandard) {
            Object fb = fieldValue(m, "itemfullBright");
            fullBright = fb instanceof Boolean && (Boolean) fb;
        }
        o.addProperty("model", m == null ? "none" : m.getClass().getSimpleName());
        o.addProperty("render_3d", render3d);
        o.addProperty("full_bright", fullBright);
        o.addProperty("is_block", isBlock);
        return o;
    }

    private static void writeJson(Gson gson, JsonElement value, File out) throws Exception {
        File tmp = new File(out.getPath() + ".tmp");
        try (Writer w = Files.newBufferedWriter(tmp.toPath(), StandardCharsets.UTF_8)) {
            gson.toJson(value, w);
        }
        if (!tmp.renameTo(out)) {
            Files.move(tmp.toPath(), out.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        }
    }

    // ------------------------------------------------------------------ biomes

    private static JsonArray exportBiomes() {
        JsonArray arr = new JsonArray();
        Registry<Biome> reg = Registries.BIOMES;
        for (String key : reg.keySet()) {
            Biome bio = reg.getItem(key);
            if (bio == null) continue;
            JsonObject o = new JsonObject();
            o.addProperty("numeric_id", reg.getNumericIdOfKey(key));
            o.addProperty("registry_key", key);
            o.addProperty("translation_key", nz(bio.translationKey, ""));
            o.addProperty("color", Integer.toUnsignedLong(bio.color));
            o.addProperty("sky_color", Integer.toUnsignedLong(safe(() -> bio.getSkyColor(bio.defaultTemperature), 0)));
            o.addProperty("default_temperature", (double) bio.defaultTemperature);
            o.addProperty("default_humidity", (double) bio.defaultHumidity);
            o.addProperty("default_variety", (double) bio.defaultVariety);
            SurfaceProperties sp = safe(bio::getSurfaceProperties);
            int top = 0, filler = 0;
            if (sp != null) {
                Block<?> t = safe(sp::getTopBlock);
                Block<?> f = safe(sp::getFillerBlock);
                if (t != null) top = t.id();
                if (f != null) filler = f.id();
            }
            o.addProperty("top_block", top);
            o.addProperty("filler_block", filler);
            List<?> blocked = bio.blockedWeathers;
            o.addProperty("has_rain", blocked == null || !blocked.contains(Weathers.OVERWORLD_RAIN));
            o.addProperty("has_snow", blocked == null || !blocked.contains(Weathers.OVERWORLD_SNOW));
            arr.add(o);
        }
        return arr;
    }

    // ----------------------------------------------------------------- recipes

    private static void exportRecipes(JsonObject bundle) {
        Map<RecipeEntryBase<?, ?, ?>, JsonObject> machines = new IdentityHashMap<>();
        JsonArray blast = new JsonArray();
        for (RecipeEntryBlastFurnace entry : Registries.RECIPES.getAllBlastFurnaceRecipes()) {
            JsonObject o = machineRecipe(entry, "minecraft:smelting/blast");
            for (RecipeSymbol input : entry.getInput()) {
                if (input != null) o.getAsJsonArray("inputs").add(ingredient(input));
            }
            o.add("output", itemStackSpec(entry.getOutput()));
            blast.add(o);
            machines.put(entry, o);
        }
        JsonArray trommel = new JsonArray();
        for (RecipeEntryTrommel entry : Registries.RECIPES.getAllTrommelRecipes()) {
            JsonObject o = machineRecipe(entry, "minecraft:trommeling");
            o.getAsJsonArray("inputs").add(ingredient(entry.getInput()));
            for (var weighted : entry.getOutput().getEntriesWithWeights()) {
                WeightedRandomLootObject loot = weighted.getObject();
                JsonObject w = new JsonObject();
                w.add("stack", itemStackSpec(loot.getDefinedItemStack()));
                w.addProperty("weight", weighted.getWeight());
                w.addProperty("min_yield", loot.isRandomYield() ? loot.getMinYield() : loot.getFixedYield());
                w.addProperty("max_yield", loot.isRandomYield() ? loot.getMaxYield() : loot.getFixedYield());
                if (loot.isRandomMeta()) {
                    JsonArray range = new JsonArray();
                    range.add(loot.getMinMeta());
                    range.add(loot.getMaxMeta());
                    w.add("meta_range", range);
                }
                o.getAsJsonArray("weighted_outputs").add(w);
            }
            trommel.add(o);
            machines.put(entry, o);
        }
        bundle.add("blast_furnace_recipes", blast);
        bundle.add("trommel_recipes", trommel);

        JsonArray arr = new JsonArray();
        // All JSON-serializable recipes (file-backed plus serializable procedural ones).
        JsonArray serialized = JsonParser.parseString(DataLoader.serializeRecipes()).getAsJsonArray();
        List<RecipeEntryBase<?, ?, ?>> serializable = Registries.RECIPES.getAllSerializableRecipes();
        if (serialized.size() != serializable.size()) {
            throw new IllegalStateException("BTA recipe serialization changed the registry length");
        }
        Set<String> seen = new java.util.HashSet<>();
        for (int i = 0; i < serialized.size(); i++) {
            JsonObject raw = serialized.get(i).getAsJsonObject();
            JsonObject machine = machines.remove(serializable.get(i));
            if (machine != null) {
                // The registry can assign a common key to distinct blast recipes.
                // Match by identity in the serializer's traversal order.
                if (!raw.get("name").equals(machine.get("name"))) {
                    throw new IllegalStateException("runtime machine recipe order disagrees with serialization");
                }
                arr.add(machine);
            } else {
                arr.add(convertRecipe(raw, null, "unknown"));
            }
            seen.add(raw.get("name").getAsString());
        }
        // Code-only recipes that have no JSON serializer (e.g. dyeing/map/firework style).
        Set<Object> serializedEntries = java.util.Collections.newSetFromMap(new IdentityHashMap<>());
        serializedEntries.addAll(serializable);
        for (RecipeEntryBase<?, ?, ?> entry : Registries.RECIPES.getAllRecipes()) {
            if (serializedEntries.contains(entry)) continue;
            JsonObject machine = machines.remove(entry);
            if (machine != null) {
                arr.add(machine);
                continue;
            }
            String name = recipeName(entry);
            if (!seen.add(name)) continue;
            arr.add(convertRecipe(null, entry, name));
        }
        if (!machines.isEmpty()) {
            throw new IllegalStateException("machine recipes missing from the combined runtime registry");
        }
        bundle.add("recipes", arr);
    }

    private static JsonObject machineRecipe(RecipeEntryBase<?, ?, ?> entry, String type) {
        JsonObject o = new JsonObject();
        o.addProperty("name", recipeName(entry));
        o.addProperty("recipe_type", type);
        o.add("pattern", new JsonArray());
        o.add("symbols", new JsonObject());
        o.add("inputs", new JsonArray());
        o.add("output", JsonNull.INSTANCE);
        o.add("weighted_outputs", new JsonArray());
        return o;
    }

    private static JsonObject ingredient(RecipeSymbol symbol) {
        JsonObject o = new JsonObject();
        JsonObject stack = symbol == null ? null : itemStackSpec(symbol.getStack());
        if (stack != null) stack.addProperty("amount", symbol.getAmount());
        o.add("stack", stack == null ? JsonNull.INSTANCE : stack);
        addNullable(o, "group", symbol == null ? null : symbol.getItemGroup());
        return o;
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static String recipeName(RecipeEntryBase<?, ?, ?> entry) {
        RecipeGroup group = entry.parent;
        String entryKey = group == null ? null : safe(() -> keyOf(group, entry));
        String groupKey = group == null ? null : safe(() -> keyOf(Registries.RECIPES.MINECRAFT, group));
        return "minecraft:" + (groupKey == null ? "unknown" : groupKey) + "/"
            + (entryKey == null ? Integer.toHexString(System.identityHashCode(entry)) : entryKey);
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static String keyOf(Registry reg, Object item) {
        return reg.getKey(item);
    }

    private static JsonObject convertRecipe(JsonObject raw, Object entry, String fallbackName) {
        JsonObject o = new JsonObject();
        if (raw == null) {
            // Procedural (code-defined) recipe with no JSON serializer.
            o.addProperty("name", fallbackName);
            o.addProperty("recipe_type", "procedural:" + entry.getClass().getSimpleName());
            o.add("pattern", new JsonArray());
            o.add("symbols", new JsonObject());
            o.add("inputs", new JsonArray());
            Object out = safe(() -> ((RecipeEntryBase<?, ?, ?>) entry).getOutput());
            JsonObject outSpec = out instanceof ItemStack ? itemStackSpec((ItemStack) out) : null;
            o.add("output", outSpec == null ? JsonNull.INSTANCE : outSpec);
            o.add("weighted_outputs", new JsonArray());
            return o;
        }
        o.addProperty("name", raw.has("name") ? raw.get("name").getAsString() : fallbackName);
        o.addProperty("recipe_type", raw.has("type") ? raw.get("type").getAsString() : "unknown");
        JsonArray pattern = new JsonArray();
        if (raw.has("pattern")) {
            for (JsonElement e : raw.getAsJsonArray("pattern")) pattern.add(e.getAsString());
        }
        o.add("pattern", pattern);
        JsonObject symbols = new JsonObject();
        if (raw.has("symbols")) {
            for (JsonElement e : raw.getAsJsonArray("symbols")) {
                JsonObject s = e.getAsJsonObject();
                symbols.add(s.get("symbol").getAsString(), ingredient(s));
            }
        }
        o.add("symbols", symbols);
        JsonArray inputs = new JsonArray();
        if (raw.has("inputs")) {
            for (JsonElement e : raw.getAsJsonArray("inputs")) inputs.add(ingredient(e.getAsJsonObject()));
        }
        for (String k : new String[]{"input", "a", "b", "tool", "repairMaterial"}) {
            if (raw.has(k) && raw.get(k).isJsonObject()) inputs.add(ingredient(raw.getAsJsonObject(k)));
        }
        o.add("inputs", inputs);
        JsonElement out = null;
        if (raw.has("result") && raw.get("result").isJsonObject()) out = stackSpec(raw.getAsJsonObject("result"));
        else if (raw.has("output") && raw.get("output").isJsonObject()) out = stackSpec(raw.getAsJsonObject("output"));
        o.add("output", out == null ? JsonNull.INSTANCE : out);
        JsonArray weighted = new JsonArray();
        if (raw.has("outputs")) {
            for (JsonElement e : raw.getAsJsonArray("outputs")) {
                JsonObject wo = e.getAsJsonObject();
                JsonObject loot = wo.has("loot") ? wo.getAsJsonObject("loot") : wo;
                if (!loot.has("stack")) continue;
                JsonObject w = new JsonObject();
                w.add("stack", stackSpec(loot.getAsJsonObject("stack")));
                w.addProperty("weight", wo.has("weight") ? wo.get("weight").getAsDouble() : 1.0);
                int min = 1, max = 1;
                if (loot.has("yield")) {
                    JsonElement y = loot.get("yield");
                    if (y.isJsonObject()) {
                        min = y.getAsJsonObject().has("min") ? y.getAsJsonObject().get("min").getAsInt() : 1;
                        max = y.getAsJsonObject().has("max") ? y.getAsJsonObject().get("max").getAsInt() : min;
                    } else {
                        min = max = y.getAsInt();
                    }
                }
                w.addProperty("min_yield", Math.max(0, min));
                w.addProperty("max_yield", Math.max(0, max));
                weighted.add(w);
            }
        }
        o.add("weighted_outputs", weighted);
        return o;
    }

    /** `{stack:{...}}`, `{group:"..."}` or a bare stack `{id:...}` -> RecipeIngredient. */
    private static JsonObject ingredient(JsonObject src) {
        JsonObject o = new JsonObject();
        if (src.has("stack") && src.get("stack").isJsonObject()) {
            o.add("stack", stackSpec(src.getAsJsonObject("stack")));
        } else if (src.has("id")) {
            o.add("stack", stackSpec(src));
        } else {
            o.add("stack", JsonNull.INSTANCE);
        }
        if (src.has("group")) o.addProperty("group", src.get("group").getAsString());
        else o.add("group", JsonNull.INSTANCE);
        return o;
    }

    private static JsonObject stackSpec(JsonObject src) {
        JsonObject o = new JsonObject();
        o.addProperty("id", src.has("id") ? src.get("id").getAsString() : "");
        o.addProperty("amount", src.has("amount") ? Math.max(0, src.get("amount").getAsInt()) : 1);
        o.addProperty("meta", src.has("meta") ? (short) src.get("meta").getAsInt() : 0);
        return o;
    }

    private static JsonObject exportItemGroups() {
        JsonObject o = new JsonObject();
        Registry<List<ItemStack>> reg = Registries.ITEM_GROUPS;
        for (String key : new java.util.TreeSet<>(reg.keySet())) {
            List<ItemStack> stacks = reg.getItem(key);
            JsonArray arr = new JsonArray();
            if (stacks != null) {
                for (ItemStack s : stacks) {
                    if (s == null) continue;
                    JsonObject spec = itemStackSpec(s);
                    if (spec != null) arr.add(spec);
                }
            }
            o.add(key, arr);
        }
        return o;
    }

    private static JsonObject itemStackSpec(ItemStack s) {
        if (s == null) return null;
        Item it = safe(s::getItem);
        if (it == null) return null;
        JsonObject spec = new JsonObject();
        spec.addProperty("id", str(it.namespaceID));
        spec.addProperty("amount", Math.max(0, Math.min(65535, s.stackSize)));
        spec.addProperty("meta", (short) safe(s::getMetadata, 0).intValue());
        return spec;
    }

    // ------------------------------------------------ achievements and stats

    private static JsonArray exportAchievements() throws ReflectiveOperationException {
        AchievementPages.init();
        List<AchievementPage> pages = AchievementPageRegistry.getInstance().getPages();
        Field descKey = Achievement.class.getDeclaredField("description");
        descKey.setAccessible(true);
        JsonArray arr = new JsonArray();
        for (Achievement achievement : Achievements.achievementList) {
            JsonObject o = new JsonObject();
            o.addProperty("id", achievement.statId.toString());
            o.addProperty("key", achievement.statId.value());
            o.addProperty("name_key", achievement.getStatKey());
            o.addProperty("desc_key", (String) descKey.get(achievement));
            addNullable(o, "parent_key", achievement.parent == null ? null : achievement.parent.statId.value());
            o.addProperty("icon_item_id", achievement.iconStack.itemID);
            o.addProperty("icon_meta", achievement.iconStack.getMetadata());
            for (int i = 0; i < pages.size(); i++) {
                var placement = pages.get(i).getEntry(achievement);
                if (placement == null) continue;
                o.addProperty("page", i);
                o.addProperty("x", placement.x);
                o.addProperty("y", placement.y);
                break;
            }
            o.addProperty("is_special", achievement.getType() == Achievement.TYPE_SPECIAL);
            o.addProperty("is_secret", achievement.getType() == Achievement.TYPE_SECRET);
            o.addProperty("clientside", achievement.clientside);
            arr.add(o);
        }
        return arr;
    }

    private static JsonArray exportStats() {
        JsonArray arr = new JsonArray();
        StatList.getAllStats().stream().filter(stat -> !stat.isAchievement())
            .sorted(Comparator.comparing(stat -> stat.statId)).forEach(stat -> {
                JsonObject o = new JsonObject();
                o.addProperty("key", stat.statId.toString());
                o.addProperty("name_key", stat.getStatKey());
                o.addProperty("kind", stat.getClass().getSimpleName());
                o.addProperty("clientside", stat.clientside);
                if (stat instanceof StatItem) o.addProperty("item_id", ((StatItem) stat).getItemID());
                if (stat instanceof StatMob) o.addProperty("entity_key", ((StatMob) stat).getMobId().toString());
                arr.add(o);
            });
        return arr;
    }

    // ---------------------------------------------------------------- entities

    private static JsonArray exportEntities() {
        JsonArray arr = new JsonArray();
        EntityDispatcher dispatcher = EntityDispatcher.getInstance();
        WorldConfiguration config = new WorldConfiguration();
        config.setWorldName("Registry export");
        config.setNumericSeed(0);
        // Non-null saved metadata avoids the new-world spawn search. No world is saved.
        World world = new World(new LevelStorageDummy() {
            @Override
            public LevelData getLevelData() {
                return new LevelData(config);
            }
        }, config, Dimension.OVERWORLD) {
            @Override
            protected ChunkProvider createChunkProvider(LevelStorage storage) {
                return new ChunkProviderClient(this);
            }

            @Override
            public void setLightningFlicker(int ticks) {}
        };
        for (var entry : dispatcher.entries) {
            if (dispatcher.entryForNumericId(entry.numericID) != entry) {
                throw new IllegalStateException("EntityDispatcher ID mismatch for " + entry.stringID);
            }
            JsonObject o = new JsonObject();
            o.addProperty("key", entry.stringID);
            o.addProperty("numeric_id", entry.numericID);
            o.addProperty("name_key", entry.nameKey);
            Class<?> type = entry.entityClass;
            MobCategory spawn = null;
            for (MobCategory category : MobCategory.values()) {
                if (category.getBaseClass().isAssignableFrom(type)) {
                    spawn = category;
                    break;
                }
            }
            if (spawn != null) o.addProperty("spawn_category", spawn.name().toLowerCase(Locale.ROOT));
            String disposition;
            if (!Mob.class.isAssignableFrom(type)) disposition = "non_mob";
            // These naturally spawning mobs retaliate even though their spawn categories differ.
            else if (MobWolf.class.isAssignableFrom(type) || MobZombiePig.class.isAssignableFrom(type)) disposition = "neutral";
            else if (spawn == null) disposition = "neutral";
            else disposition = spawn.isPeaceful() ? "passive" : "hostile";
            o.addProperty("classification", disposition);
            Entity entity = createProbeEntity(entry, world);
            o.addProperty("width", entity.bbWidth);
            o.addProperty("height", entity.bbHeight);
            if (entity instanceof Mob) o.addProperty("max_health", ((Mob) entity).getMaxHealth());
            arr.add(o);
        }
        return arr;
    }

    private static Entity createProbeEntity(EntityDispatcher.EntityDispatcherEntry<?> entry, World world) {
        if (!(entry.factory instanceof EntityDontUseFactory)) return entry.factory.createEntity(world);
        // The abstract base mob and player are registered with deliberately disabled factories.
        if (entry.entityClass == Mob.class) return new Mob(world) {};
        if (entry.entityClass == Player.class) {
            return new Player(world) {
                @Override public void animate4() {}
                @Override public void sendMessage(boolean actionBar, TextFormatting.Base format, String message) {}
                @Override public void sendMessageTranslated(boolean actionBar, TextFormatting.Base format,
                        String key, String... args) {}
            };
        }
        throw new IllegalStateException("no metadata factory for " + entry.stringID);
    }

    // ------------------------------------------------------------- world types

    private static JsonArray exportWorldTypes() {
        JsonArray arr = new JsonArray();
        Registry<WorldType> reg = Registries.WORLD_TYPES;
        Map<WorldType, Integer> dimensions = worldTypeDimensions();
        for (String key : new java.util.TreeSet<>(reg.keySet())) {
            WorldType wt = reg.getItem(key);
            if (wt == null) continue;
            JsonObject o = new JsonObject();
            o.addProperty("key", key);
            o.addProperty("translation_key", wt.getLanguageKey());
            o.addProperty("min_y", wt.getMinY(null));
            o.addProperty("max_y", wt.getMaxY(null));
            o.addProperty("ocean_y", wt.getOceanY());
            o.addProperty("sea_level", wt.getOceanY());
            Weather weather = wt.getDefaultWeather();
            addNullable(o, "default_weather", weather == null ? null : weather.getLanguageKey());
            o.addProperty("dimension_id", dimensions.get(wt));
            exportSeasons(o, wt.getSeasonConfig());
            arr.add(o);
        }
        return arr;
    }

    private static Map<WorldType, Integer> worldTypeDimensions() {
        Map<WorldType, Integer> dimensions = new IdentityHashMap<>();
        for (WorldTypeGroups.Group group : WorldTypeGroups.GROUPS) {
            for (Dimension dimension : Dimension.getDimensionList().values()) {
                dimensions.putIfAbsent(group.get(dimension), dimension.id);
            }
        }
        // The runtime tags cover alternate types that are absent from world-selection groups.
        for (WorldType type : Registries.WORLD_TYPES) {
            if (type.hasTag(WorldTypeTags.OVERWORLD)) dimensions.put(type, Dimension.OVERWORLD.id);
            if (type.hasTag(WorldTypeTags.NETHER)) dimensions.put(type, Dimension.NETHER.id);
            if (type.hasTag(WorldTypeTags.DRIFT)) dimensions.put(type, Dimension.DRIFT.id);
        }
        return dimensions;
    }

    private static void exportSeasons(JsonObject world, SeasonConfig config) {
        JsonObject o = new JsonObject();
        JsonArray seasons = new JsonArray();
        Season first = null;
        if (config instanceof SeasonConfigCycle) {
            SeasonConfigCycle cycle = (SeasonConfigCycle) config;
            o.addProperty("is_cycle", true);
            for (Season season : cycle.getSeasons()) {
                if (first == null) first = season;
                seasons.add(seasonDef(season, cycle.getSeasonLength(season)));
            }
        } else if (config instanceof SeasonConfigSingle) {
            first = ((SeasonConfigSingle) config).getSingleSeason();
            o.addProperty("is_cycle", false);
            seasons.add(seasonDef(first, null));
        } else if (config != null) {
            throw new IllegalStateException("unknown season config " + config.getClass());
        }
        o.add("seasons", seasons);
        world.add("season_config", config == null ? JsonNull.INSTANCE : o);
        String id = first == null ? null : first.getId();
        addNullable(world, "default_season", "null".equals(id) ? null : id);
    }

    private static JsonObject seasonDef(Season season, Integer lengthDays) {
        JsonObject o = new JsonObject();
        o.addProperty("key", season.getId());
        o.addProperty("name_key", season.getLanguageKey());
        o.addProperty("length_days", lengthDays);
        return o;
    }

    /** Reflectively read a (possibly private/inherited) field; null if absent. */
    private static Object fieldValue(Object o, String name) {
        for (Class<?> c = o.getClass(); c != null; c = c.getSuperclass()) {
            try {
                Field f = c.getDeclaredField(name);
                f.setAccessible(true);
                return f.get(o);
            } catch (NoSuchFieldException e) {
                // keep walking
            } catch (Throwable t) {
                return null;
            }
        }
        return null;
    }

    private static int[] staticIntArray(Class<?> type, String name) throws ReflectiveOperationException {
        Field f = type.getDeclaredField(name);
        f.setAccessible(true);
        return (int[]) f.get(null);
    }

    private static Map<String, ToolMaterial> toolMaterials() throws ReflectiveOperationException {
        Map<String, ToolMaterial> materials = new TreeMap<>();
        for (Field f : ToolMaterial.class.getFields()) {
            if (Modifier.isStatic(f.getModifiers()) && f.getType() == ToolMaterial.class) {
                materials.put(f.getName(), (ToolMaterial) f.get(null));
            }
        }
        return materials;
    }

    // ----------------------------------------------------------------- helpers

    private static void indexMaterialNames() {
        for (Field f : Materials.class.getFields()) {
            if (!Modifier.isStatic(f.getModifiers()) || !Material.class.isAssignableFrom(f.getType())) continue;
            try {
                Material m = (Material) f.get(null);
                if (m != null) MATERIAL_NAMES.putIfAbsent(m, f.getName().toLowerCase());
            } catch (Throwable ignored) {
            }
        }
    }

    private static String iconName(IconCoordinate ic) {
        if (ic == null || ic.namespaceId == null) return null;
        return ic.namespaceId.toString();
    }

    private static JsonArray toArray(String[] values) {
        JsonArray a = new JsonArray();
        for (String v : values) {
            if (v == null) a.add(JsonNull.INSTANCE);
            else a.add(v);
        }
        return a;
    }

    private static void addNullable(JsonObject o, String key, String value) {
        if (value == null) o.add(key, JsonNull.INSTANCE);
        else o.addProperty(key, value);
    }

    private static String str(Object o) {
        return o == null ? "" : o.toString();
    }

    private static String nz(String s, String d) {
        return s == null ? d : s;
    }

    private static float fin(float v) {
        if (Float.isNaN(v)) return 0f;
        if (Float.isInfinite(v)) return v > 0 ? Float.MAX_VALUE : -Float.MAX_VALUE;
        return v;
    }

    private static int clampU8(int v) {
        return Math.max(0, Math.min(255, v));
    }

    private static void phase(String name, long t0) {
        System.err.println("BtaExporter phase " + name + " at " + (System.nanoTime() - t0) / 1_000_000L + "ms");
    }

    private static void warn(String s) {
        warnings.add(s);
    }

    interface ThrowingSupplier<T> {
        T get() throws Throwable;
    }

    private static <T> T safe(ThrowingSupplier<T> s) {
        try {
            return s.get();
        } catch (Throwable t) {
            return null;
        }
    }

    private static <T> T safe(ThrowingSupplier<T> s, T fallback) {
        try {
            T v = s.get();
            return v == null ? fallback : v;
        } catch (Throwable t) {
            return fallback;
        }
    }
}
