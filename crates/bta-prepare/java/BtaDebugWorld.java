import net.minecraft.core.block.Block;
import net.minecraft.core.block.Blocks;
import net.minecraft.core.block.entity.TileEntityDispatcher;
import net.minecraft.core.block.entity.TileEntitySign;
import net.minecraft.core.data.gamerule.GameRules;
import net.minecraft.core.entity.EntityDispatcher;
import net.minecraft.core.entity.Mob;
import net.minecraft.core.entity.animal.MobButterfly;
import net.minecraft.core.entity.animal.MobSheep;
import net.minecraft.core.entity.factories.EntityDontUseFactory;
import net.minecraft.core.enums.Difficulty;
import net.minecraft.core.enums.EnumFireSpread;
import net.minecraft.core.item.block.ItemBlock;
import net.minecraft.core.player.inventory.menu.MenuInventoryCreative;
import net.minecraft.core.util.helper.DyeColor;
import net.minecraft.core.world.Dimension;
import net.minecraft.core.world.World;
import net.minecraft.core.world.biome.Biome;
import net.minecraft.core.world.chunk.Chunk;
import net.minecraft.core.world.chunk.ChunkLoaderRegion;
import net.minecraft.core.world.chunk.provider.ChunkProvider;
import net.minecraft.core.world.pos.ChunkPos;
import net.minecraft.core.world.save.LevelData;
import net.minecraft.core.world.save.LevelStorage;
import net.minecraft.core.world.save.LevelStorageCore;
import net.minecraft.core.world.save.mcregion.SaveFormat19135;
import net.minecraft.core.world.settings.WorldConfiguration;
import net.minecraft.core.world.type.WorldTypeGroups;
import net.minecraft.core.world.type.WorldTypes;
import org.useless.seedviewer.bta.worldloader.ChunkLoaderEmpty;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.function.Consumer;

/** Builds original, local fixtures using the installed Java BTA save writer. */
public final class BtaDebugWorld {
    private static final int FLOOR_Y = 63;
    private static final int GALLERY_X = -128;
    private static final int BLOCK_START_Z = 56;
    private static final int MOB_SPACING = 10;

    private record Sample(Block<?> block, int metadata, int x, int y, int z) {}
    private record DisplayMob(String id, String label, int x, int y, int z) {}

    private static final class Fixture extends World {
        private final Map<ChunkPos, Chunk> chunks = new LinkedHashMap<>();

        Fixture(LevelStorage storage, WorldConfiguration config) {
            super(storage, config, Dimension.OVERWORLD);
        }

        @Override
        protected ChunkProvider createChunkProvider(LevelStorage storage) {
            return new ChunkLoaderEmpty(this);
        }

        @Override protected void getInitialSpawnLocation(Biome biome) {}
        @Override public void setLightningFlicker(int ticks) {}

        Chunk exhibitChunk(int x, int z) {
            return chunks.computeIfAbsent(new ChunkPos(x >> 4, z >> 4), pos ->
                getWorldType().createChunkGenerator(this).generate(pos.x, pos.z));
        }

        void block(int x, int y, int z, Block<?> block, int meta) {
            Chunk chunk = exhibitChunk(x, z);
            var section = chunk.getSection(y >> 4);
            section.setBlock(x & 15, y & 15, z & 15, block.id());
            section.setData(x & 15, y & 15, z & 15, meta);
        }

        void save(SaveFormat19135 format, LevelStorageCore storage, boolean relight) throws IOException {
            LevelData level = getLevelData();
            level.setSaveVersion(format.getSaveVersion());
            storage.saveLevelData(level);
            storage.saveDimensionData(0, getDimensionData());
            var loader = new ChunkLoaderRegion(format.getDimensionRootDir(level.getWorldName(), Dimension.OVERWORLD));
            for (Chunk chunk : chunks.values()) {
                if (relight) chunk.recalcHeightmapAndLightmap();
                chunk.isTerrainPopulated = true;
                loader.saveChunk(this, chunk);
            }
            format.flushCache();
            // Read back every emitted chunk through BTA's production chunk decoder.
            for (var entry : chunks.entrySet()) {
                ChunkPos pos = entry.getKey();
                Chunk expected = entry.getValue();
                Chunk actual = loader.loadChunk(this, pos.x, pos.z);
                if (actual == null) throw new IOException("Missing written chunk " + pos);
                for (int section = 0; section < 16; section++) {
                    var a = actual.getSection(section);
                    var e = expected.getSection(section);
                    for (int y = 0; y < 16; y++) {
                        for (int z = 0; z < 16; z++) {
                            for (int x = 0; x < 16; x++) {
                                if (a.getBlock(x, y, z) != e.getBlock(x, y, z)
                                    || a.getData(x, y, z) != e.getData(x, y, z)) {
                                    throw new IOException("Block round trip differs in " + pos);
                                }
                            }
                        }
                    }
                    var actualMobs = a.entities.stream().map(Fixture::mobLabel).sorted().toList();
                    var expectedMobs = e.entities.stream().map(Fixture::mobLabel).sorted().toList();
                    if (!actualMobs.equals(expectedMobs)) {
                        throw new IOException("Mob round trip differs in " + pos + ": " + actualMobs);
                    }
                }
            }
            format.flushCache();
        }

        private static String mobLabel(net.minecraft.core.entity.Entity entity) {
            Mob mob = (Mob) entity;
            int variant = mob instanceof MobButterfly butterfly ? butterfly.getColor()
                : mob instanceof MobSheep sheep ? sheep.getFleeceColor().ordinal() : mob.getSkinVariant();
            return mob.getClass().getName() + "/" + mob.nickname + "/" + mob.noAI + "/" + variant
                + "/" + mob.x + "/" + mob.y + "/" + mob.z;
        }
    }

    public static void main(String[] args) throws Exception {
        if (args.length < 1 || args.length > 3) {
            throw new IllegalArgumentException("Usage: BtaDebugWorld.java <new output directory> [gallery name [seed]]");
        }
        Class.forName("org.useless.seedviewer.bta.BTAChunkProvider");
        EntityDispatcher.init();
        TileEntityDispatcher.init();
        Path output = Path.of(args[0]).toAbsolutePath();
        Files.createDirectories(output.getParent());
        Files.createDirectory(output);

        var blocks = Arrays.stream(Blocks.blocksList)
            .filter(block -> block != null && block.id() != 0).toList();
        writeGallery(output, blocks, args.length >= 2 ? args[1] : "BTA Debug Gallery",
            args.length == 3 ? Long.parseLong(args[2]) : 801L);
        if (args.length == 1) {
            writeMetadataArchive(output, blocks);
            System.out.printf("Saved %d non-air blocks and %,d raw metadata cases under %s%n",
                blocks.size(), blocks.size() * 256, output);
        }
        // BTA's human mob can start a background skin fetch during decoding.
        System.exit(0);
    }

    private static Fixture newFixture(LevelStorageCore storage, String name, int spawnX, int spawnZ, long seed) {
        WorldConfiguration config = new WorldConfiguration();
        config.setWorldName(name);
        config.setNumericSeed(seed);
        config.setCheatsEnabled(true);
        config.setWorldTypeGroup(new WorldTypeGroups.Group(WorldTypes.DEBUG)
            .with(Dimension.OVERWORLD, WorldTypes.DEBUG));
        config.getGameRules().setValue(GameRules.RANDOM_TICK_SPEED, 0);
        config.getGameRules().setValue(GameRules.DO_DAY_CYCLE, false);
        config.getGameRules().setValue(GameRules.DO_WEATHER_CYCLE, false);
        config.getGameRules().setValue(GameRules.FIRE_SPREAD, EnumFireSpread.NONE);
        config.getGameRules().setValue(GameRules.DO_FIRE_BURN, false);
        config.getGameRules().setValue(GameRules.DO_MOB_GRIEFING, false);
        config.getGameRules().setValue(GameRules.DO_EXPLOSION_GRIEFING, false);
        config.getSpawnerConfig().setPassiveSpawning(false);
        config.getSpawnerConfig().setHostileSpawning(false);
        Fixture world = new Fixture(storage, config);
        world.getLevelData().getSpawnPos().set(spawnX, FLOOR_Y + 1, spawnZ);
        world.getLevelData().setWorldTime(6000);
        world.getLevelData().setDifficulty(Difficulty.NORMAL, true);
        return world;
    }

    private static void writeGallery(Path output, List<Block<?>> blocks, String name, long seed) throws IOException {
        var format = new SaveFormat19135(output.toFile());
        var storage = new LevelStorageCore(format, output.toFile(), name);
        Fixture world = newFixture(storage, name, -64, 2, seed);

        Map<Integer, TreeSet<Integer>> creative = new TreeMap<>();
        for (var item : MenuInventoryCreative.creativeContents) {
            if (item != null && item.getItem() instanceof ItemBlock<?> blockItem) {
                creative.computeIfAbsent(blockItem.getBlock().id(), id -> new TreeSet<>())
                    .add(item.getMetadata() & 255);
            }
        }
        List<Sample> samples = new ArrayList<>();
        for (Block<?> block : blocks) {
            var metadata = creative.get(block.id());
            if (metadata == null) metadata = new TreeSet<>(List.of(0));
            for (int meta : metadata) {
                int index = samples.size();
                int x = GALLERY_X + 2 + (index % 31) * 4;
                int z = BLOCK_START_Z + (index / 31) * 4;
                samples.add(new Sample(block, meta, x, FLOOR_Y + 1, z));
            }
        }
        for (int z = 0; z <= samples.get(samples.size() - 1).z() + 2; z++) {
            for (int x = GALLERY_X; x <= -5; x++) {
                Block<?> floor = (x == -64 || z == BLOCK_START_Z - 2)
                    ? Blocks.BRICK_STONE_POLISHED : Blocks.PLANKS_OAK;
                world.block(x, FLOOR_Y, z, floor, 0);
            }
        }
        for (Sample sample : samples) {
            var block = sample.block();
            int x = sample.x(), y = sample.y(), z = sample.z();
            world.block(x, y, z, block, sample.metadata());
            if (block.entitySupplier != null) {
                world.exhibitChunk(x, z).setTileEntity(x & 15, y, z & 15, block.entitySupplier.get());
            }
            if (block == Blocks.FLUID_WATER_STILL || block == Blocks.FLUID_WATER_FLOWING
                || block == Blocks.FLUID_LAVA_STILL || block == Blocks.FLUID_LAVA_FLOWING) {
                for (int[] offset : new int[][] {{-1, 0}, {1, 0}, {0, -1}, {0, 1}}) {
                    world.block(x + offset[0], y, z + offset[1], Blocks.GLASS, 0);
                }
            }
        }
        sign(world, -64, 5, "BTA DEBUG", "Mobs ahead", "Blocks at Z 56", "Floor Y 63");

        List<DisplayMob> mobs = new ArrayList<>();
        for (var entry : EntityDispatcher.getInstance().entries) {
            if (!Mob.class.isAssignableFrom(entry.entityClass) || entry.factory instanceof EntityDontUseFactory) {
                continue;
            }
            String label = entry.namespaceID.toString().replace("minecraft:", "");
            if (entry.entityClass == MobButterfly.class) {
                for (var color : List.of(MobButterfly.COLOR_BLUE, MobButterfly.COLOR_ORANGE,
                    MobButterfly.COLOR_PINK, MobButterfly.COLOR_SILVER)) {
                    placeMob(world, mobs, entry, label + " " + color.name(),
                        mob -> ((MobButterfly) mob).setColor(color.id()));
                }
            } else if (entry.entityClass == MobSheep.class) {
                for (DyeColor color : DyeColor.values()) {
                    placeMob(world, mobs, entry, label + " " + color.name(),
                        mob -> ((MobSheep) mob).setFleeceColor(color));
                }
            } else {
                placeMob(world, mobs, entry, label, mob -> {});
            }
        }
        world.save(format, storage, true);

        var index = new ArrayList<>(List.of("id\tblock\tmetadata\tx\ty\tz"));
        for (Sample s : samples) index.add(row(s.block().id(), s.block().namespaceId(), s.metadata(), s.x(), s.y(), s.z()));
        Files.write(output.resolve("gallery-blocks.tsv"), index);
        index = new ArrayList<>(List.of("id\tlabel\tx\ty\tz"));
        for (DisplayMob m : mobs) index.add(row(m.id(), m.label(), m.x(), m.y(), m.z()));
        Files.write(output.resolve("gallery-mobs.tsv"), index);
        System.out.printf("Gallery: %d block exhibits, %d mobs%n", samples.size(), mobs.size());
    }

    private static void sign(Fixture world, int x, int z, String... lines) {
        int y = FLOOR_Y + 1;
        world.block(x, y, z, Blocks.SIGN_POST_PLANKS_OAK, 0);
        var sign = new TileEntitySign();
        System.arraycopy(lines, 0, sign.signText, 0, lines.length);
        world.exhibitChunk(x, z).setTileEntity(x & 15, y, z & 15, sign);
    }

    private static void placeMob(Fixture world, List<DisplayMob> index,
        EntityDispatcher.EntityDispatcherEntry<?> entry, String label, Consumer<Mob> setVariant) {
        Mob mob = (Mob) entry.factory.createEntity(world);
        int x = GALLERY_X + 7 + index.size() % 12 * MOB_SPACING;
        int z = 14 + index.size() / 12 * MOB_SPACING;
        int y = FLOOR_Y + 1;
        mob.setPos(x + 0.5, y, z + 0.5);
        mob.setRot(180, 0);
        mob.setHealthRaw(mob.getMaxHealth());
        mob.setNickname(label);
        mob.noAI = true;
        setVariant.accept(mob);
        if (!world.exhibitChunk(x, z).addEntity(mob)) {
            throw new IllegalStateException("Could not add " + entry.namespaceID);
        }
        index.add(new DisplayMob(entry.namespaceID.toString(), label, x, y, z));
    }

    private static void writeMetadataArchive(Path output, List<Block<?>> blocks) throws IOException {
        String name = "BTA Raw Metadata";
        var format = new SaveFormat19135(output.toFile());
        var storage = new LevelStorageCore(format, output.toFile(), name);
        Fixture world = newFixture(storage, name, -48, 0, 801L);
        var index = new ArrayList<>(List.of("id\tblock\tx\tz"));
        for (int i = 0; i < blocks.size(); i++) {
            Block<?> block = blocks.get(i);
            int x = -64 + i % 32, z = i / 32;
            // The metadata byte is encoded by Y. Keep raw/invalid states away from the gallery.
            for (int y = 0; y < 256; y++) world.block(x, y, z, block, y);
            index.add(row(block.id(), block.namespaceId(), x, z));
        }
        world.save(format, storage, false);
        Files.write(output.resolve("raw-metadata-columns.tsv"), index);
    }

    private static String row(Object... cells) {
        return String.join("\t", Arrays.stream(cells).map(Object::toString).toList());
    }
}
