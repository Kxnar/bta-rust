import com.google.gson.Gson;
import com.mojang.nbt.NbtIo;
import com.mojang.nbt.tags.CompoundTag;
import net.minecraft.client.option.GameSettings;
import net.minecraft.client.render.LightmapHelper;
import net.minecraft.client.render.camera.ICamera;
import net.minecraft.client.render.colorizer.Colorizers;
import net.minecraft.client.render.culling.CameraFrustum;
import net.minecraft.client.render.worldtype.WorldTypeFX;
import net.minecraft.client.render.worldtype.WorldTypeFXDispatcher;
import net.minecraft.client.world.WorldClient;
import net.minecraft.core.achievement.Achievement;
import net.minecraft.core.achievement.Achievements;
import net.minecraft.core.block.Block;
import net.minecraft.core.block.Blocks;
import net.minecraft.core.data.DataLoader;
import net.minecraft.core.data.registry.Registries;
import net.minecraft.core.entity.EntityDispatcher;
import net.minecraft.core.item.Item;
import net.minecraft.core.world.Dimension;
import net.minecraft.core.world.ProgressListener;
import net.minecraft.core.world.biome.Biome;
import net.minecraft.core.world.biome.provider.BiomeProvider;
import net.minecraft.core.world.chunk.Chunk;
import net.minecraft.core.world.chunk.ChunkLoaderLegacy;
import net.minecraft.core.world.chunk.ChunkSection;
import net.minecraft.core.world.chunk.provider.ChunkProvider;
import net.minecraft.core.world.chunk.reader.ChunkReader;
import net.minecraft.core.world.generate.chunk.ChunkGenerator;
import net.minecraft.core.world.noise.FractalNoise3D;
import net.minecraft.core.world.noise.ImprovedPerlinNoise;
import net.minecraft.core.world.noise.SimplexNoise;
import net.minecraft.core.world.pos.ChunkPos;
import net.minecraft.core.world.pos.ChunkPosc;
import net.minecraft.core.world.pos.ChunkTilePos;
import net.minecraft.core.world.pos.TilePos;
import net.minecraft.core.world.save.LevelStorage;
import net.minecraft.core.world.save.LevelStorageDummy;
import net.minecraft.core.world.save.mcregion.RegionFile;
import net.minecraft.core.world.season.Season;
import net.minecraft.core.world.season.SeasonManager;
import net.minecraft.core.world.settings.WorldConfiguration;
import net.minecraft.core.world.type.WorldType;
import net.minecraft.core.world.type.WorldTypeGroups;
import net.minecraft.core.world.type.WorldTypes;
import net.minecraft.core.world.weather.Weather;
import net.minecraft.core.world.weather.Weathers;
import org.joml.Vector3fc;
import org.useless.seedviewer.bta.worldloader.ChunkLoaderEmpty;

import java.io.IOException;
import java.io.PrintStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.HexFormat;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import java.util.TreeMap;

public final class BtaOracle {
    private static final int SIDE = 16;
    private static final int HEIGHT = 256;
    // ChunkSection.getBlockId strips the upper two bits in BTA 8.0.1.
    private static final int BLOCK_ID_MASK = 0x3fff;
    private static boolean bootstrapped = false;
    private static boolean extendedBootstrapped = false;

    public static void main(String[] args) throws Exception {
        PrintStream jsonOut = System.out;
        // BTA initialization and logging may write to stdout. Reserve it for JSON.
        System.setOut(System.err);
        if (args.length == 0) {
            throw new IllegalArgumentException(
                "Expected rng, noise, chunk-gen, chunk-gen-real, chunk-decorated, atmosphere, "
                    + "lightmap, chunk-read, or registry-summary");
        }
        Object result = switch (args[0]) {
            case "rng" -> {
                requireArgs(args, 2);
                yield rng(Long.parseLong(args[1]), Integer.parseInt(args[2]));
            }
            case "noise" -> {
                requireArgs(args, 1);
                yield noise(Long.parseLong(args[1]));
            }
            case "chunk-gen" -> {
                requireArgs(args, 4);
                yield chunkGen(args[1], Long.parseLong(args[2]),
                    Integer.parseInt(args[3]), Integer.parseInt(args[4]), false);
            }
            case "chunk-gen-real" -> {
                requireArgs(args, 4);
                yield chunkGen(args[1], Long.parseLong(args[2]),
                    Integer.parseInt(args[3]), Integer.parseInt(args[4]), true);
            }
            case "loaded-trace" -> {
                if (args.length != 5) requireArgs(args, 6);
                yield loadedTrace(args[1], Long.parseLong(args[2]), Path.of(args[3]), Path.of(args[4]),
                    args.length > 6 ? Integer.parseInt(args[5]) : -1, args.length > 6 ? Path.of(args[6]) : null);
            }
            case "loaded-region" -> {
                requireArgs(args, 7);
                yield loadedRegion(args[1], Long.parseLong(args[2]), Integer.parseInt(args[3]),
                    Integer.parseInt(args[4]), Integer.parseInt(args[5]), Path.of(args[6]), Path.of(args[7]));
            }
            case "chunk-decorated" -> {
                requireArgs(args, 4);
                yield chunkDecorated(args[1], Long.parseLong(args[2]),
                    Integer.parseInt(args[3]), Integer.parseInt(args[4]));
            }
            case "atmosphere" -> {
                requireArgs(args, 6);
                yield atmosphere(args[1], Long.parseLong(args[2]), Long.parseLong(args[3]),
                    Double.parseDouble(args[4]), Double.parseDouble(args[5]), Double.parseDouble(args[6]));
            }
            case "lightmap" -> {
                requireArgs(args, 4);
                if (!args[4].equals("true") && !args[4].equals("false")) {
                    throw new IllegalArgumentException("colorized must be true or false");
                }
                yield lightmap(Integer.parseInt(args[1]), Float.parseFloat(args[2]),
                    Float.parseFloat(args[3]), Boolean.parseBoolean(args[4]));
            }
            case "chunk-read" -> {
                requireArgs(args, 3);
                yield chunkRead(Path.of(args[1]), Integer.parseInt(args[2]), Integer.parseInt(args[3]));
            }
            case "registry-summary" -> {
                requireArgs(args, 0);
                yield registrySummary();
            }
            default -> throw new IllegalArgumentException("Unknown command: " + args[0]);
        };
        jsonOut.println(new Gson().toJson(result));
    }

    private static void requireArgs(String[] args, int count) {
        if (args.length != count + 1) {
            throw new IllegalArgumentException(args[0] + " requires " + count + " arguments");
        }
    }

    private static void bootstrapCore() throws ClassNotFoundException {
        if (!bootstrapped) {
            // Initialize the same core registries as BTA 8.0.1 headless startup.
            Class.forName("org.useless.seedviewer.bta.BTAChunkProvider");
            bootstrapped = true;
        }
    }

    private static void bootstrapExtended() throws ClassNotFoundException {
        bootstrapCore();
        if (!extendedBootstrapped) {
            Achievements.init();
            EntityDispatcher.init();
            for (String file : new String[] {"blast_furnace", "furnace", "trommel", "workbench"}) {
                DataLoader.loadRecipesFromFile("/recipes/" + file + ".json");
            }
            extendedBootstrapped = true;
        }
    }

    private static WorldType resolveWorldType(String type) throws ClassNotFoundException {
        bootstrapCore();
        String key = type.startsWith("minecraft:") ? type.substring("minecraft:".length()) : type;
        WorldType wt = switch (key) {
            case "overworld.default" -> WorldTypes.OVERWORLD_DEFAULT;
            case "overworld.extended" -> WorldTypes.OVERWORLD_EXTENDED;
            case "flat" -> WorldTypes.FLAT;
            case "nether.default" -> WorldTypes.NETHER_DEFAULT;
            case "nether.beta_173", "nether.b173" -> WorldTypes.NETHER_BETA_173;
            case "nether.skyblock" -> WorldTypes.NETHER_SKYBLOCK;
            case "drift.default" -> WorldTypes.DRIFT_DEFAULT;
            case "overworld.floating" -> WorldTypes.OVERWORLD_FLOATING;
            case "overworld.amplified" -> WorldTypes.OVERWORLD_AMPLIFIED;
            case "overworld.retro" -> WorldTypes.OVERWORLD_RETRO;
            case "overworld.islands" -> WorldTypes.OVERWORLD_ISLANDS;
            case "overworld.winter" -> WorldTypes.OVERWORLD_WINTER;
            case "overworld.hell" -> WorldTypes.OVERWORLD_HELL;
            case "overworld.woods" -> WorldTypes.OVERWORLD_WOODS;
            case "overworld.paradise" -> WorldTypes.OVERWORLD_PARADISE;
            case "overworld.inland" -> WorldTypes.OVERWORLD_INLAND;
            case "overworld.classic" -> WorldTypes.OVERWORLD_CLASSIC;
            case "overworld.indev" -> WorldTypes.OVERWORLD_INDEV;
            case "overworld.skyblock" -> WorldTypes.OVERWORLD_SKYBLOCK;
            case "overworld.beta_173", "overworld.b173" -> WorldTypes.OVERWORLD_BETA_173;
            case "empty" -> WorldTypes.EMPTY;
            case "debug" -> WorldTypes.DEBUG;
            default -> {
                WorldType byKey = Registries.WORLD_TYPES.getItem(type);
                if (byKey == null) {
                    byKey = Registries.WORLD_TYPES.getItem("minecraft:" + key);
                }
                if (byKey == null) {
                    byKey = Registries.WORLD_TYPES.getItem(key);
                }
                if (byKey == null) {
                    throw new IllegalArgumentException("Unsupported world type: " + type);
                }
                yield byKey;
            }
        };
        return wt;
    }

    private static Dimension resolveDimension(String type) {
        String key = type.startsWith("minecraft:") ? type.substring("minecraft:".length()) : type;
        if (key.startsWith("nether.")) {
            return Dimension.NETHER;
        }
        if (key.startsWith("drift.")) {
            return Dimension.DRIFT;
        }
        return Dimension.OVERWORLD;
    }

    private record RandomSample(int nextInt, int nextInt256, long nextLong,
                                double nextDouble, double nextFloat) {}

    private static Object rng(long seed, int count) {
        if (count < 0) {
            throw new IllegalArgumentException("RNG sample count must be nonnegative");
        }
        Random random = new Random(seed);
        var samples = new ArrayList<RandomSample>(count);
        for (int i = 0; i < count; i++) {
            // Widen nextFloat so JSON carries the exact value of the Java float.
            samples.add(new RandomSample(random.nextInt(), random.nextInt(256),
                random.nextLong(), random.nextDouble(), random.nextFloat()));
        }
        return Map.of("seed", seed, "samples", samples);
    }

    private static Object noise(long seed) throws Exception {
        var world = new HeadlessWorld("overworld.default", seed);
        BiomeProvider climate = world.getBiomeProvider();
        var perlin16 = new FractalNoise3D<>(ImprovedPerlinNoise.genOctaves(seed, 16, 0));
        var perlin8 = new FractalNoise3D<>(ImprovedPerlinNoise.genOctaves(seed, 8, 32));
        var perlin4 = new FractalNoise3D<>(ImprovedPerlinNoise.genOctaves(seed, 4, 40));
        var simplex = SimplexNoise.genOctaves(seed, 1)[0];
        var samples = new ArrayList<Map<String, Object>>();
        for (int[] pos : new int[][] {{0, 0, 0}, {1, 7, 13}, {-1, 20, -13}, {12345, 64, -6789}}) {
            int x = pos[0], y = pos[1], z = pos[2];
            Map<String, Object> sample = new LinkedHashMap<>();
            sample.put("x", x);
            sample.put("y", y);
            sample.put("z", z);
            sample.put("perlin_16_0", perlin16.getValue(x, y, z));
            sample.put("perlin_8_32", perlin8.getValue(x, y, z));
            sample.put("perlin_4_40", perlin4.getValue(x, y, z));
            sample.put("simplex", simplex.getValue(x, z));
            sample.put("temperature", climate.getTemperature(x, z));
            sample.put("humidity", climate.getHumidity(x, z));
            sample.put("variety", climate.getVariety(x, z));
            samples.add(sample);
        }
        return Map.of("seed", seed, "samples", samples);
    }

    private static WorldConfiguration configuration(String type, long seed) throws ClassNotFoundException {
        WorldType worldType = resolveWorldType(type);
        Dimension dim = resolveDimension(type);
        WorldConfiguration config = new WorldConfiguration();
        config.setNumericSeed(seed);
        config.setWorldTypeGroup(new WorldTypeGroups.Group(worldType).with(dim, worldType));
        return config;
    }

    private static final class HeadlessWorld extends WorldClient {
        private float ambient;

        HeadlessWorld(String type, long seed) throws ClassNotFoundException {
            super(null, new LevelStorageDummy(), configuration(type, seed), resolveDimension(type));
        }

        @Override
        protected ChunkProvider createChunkProvider(LevelStorage storage) {
            return new ChunkLoaderEmpty(this);
        }

        @Override
        protected void getInitialSpawnLocation(Biome biome) {}

        @Override
        public float getAmbientBrightness(float partialTick) {
            return ambient;
        }
    }

    private static long packChunkKey(int cx, int cz) {
        return (((long) cx) << 32) | (cz & 0xffffffffL);
    }

    private static final class InMemoryChunkProvider implements ChunkProvider {
        private final RealHeadlessWorld world;
        private final Map<Long, Chunk> chunks = new HashMap<>();
        private ChunkGenerator generator;
        private Chunk blank;

        InMemoryChunkProvider(RealHeadlessWorld world) {
            this.world = world;
        }

        ChunkGenerator generator() {
            if (generator == null) {
                generator = world.getWorldType().createChunkGenerator(world);
            }
            return generator;
        }

        private Chunk blankChunk() {
            if (blank == null) {
                blank = new Chunk(world, 0, 0);
                blank.init();
            }
            return blank;
        }

        Chunk ensureBaseChunk(int cx, int cz) {
            long key = packChunkKey(cx, cz);
            Chunk existing = chunks.get(key);
            if (existing != null) {
                return existing;
            }
            Chunk generated = generator().generate(cx, cz);
            chunks.put(key, generated);
            return generated;
        }

        @Override
        public boolean isChunkLoaded(ChunkPosc pos) {
            return chunks.containsKey(packChunkKey(pos.x(), pos.z()));
        }

        @Override
        public Chunk provideChunk(ChunkPosc pos, boolean load) {
            Chunk existing = chunks.get(packChunkKey(pos.x(), pos.z()));
            if (existing != null) {
                return existing;
            }
            if (load) {
                return ensureBaseChunk(pos.x(), pos.z());
            }
            return blankChunk();
        }

        @Override
        public Chunk prepareChunk(ChunkPosc pos, boolean load) {
            return provideChunk(pos, load);
        }

        @Override
        public void regenerateChunk(ChunkPosc pos) {
            chunks.remove(packChunkKey(pos.x(), pos.z()));
            ensureBaseChunk(pos.x(), pos.z());
        }

        @Override
        public void populate(ChunkPosc pos) {
            Chunk chunk = ensureBaseChunk(pos.x(), pos.z());
            if (!chunk.isTerrainPopulated) {
                chunk.isTerrainPopulated = true;
                generator().decorate(chunk);
            }
        }

        @Override
        public void setCurrentChunkOver(ChunkPosc pos) {}

        @Override
        public boolean saveChunks(boolean saveExtra, ProgressListener listener) {
            return true;
        }

        @Override
        public boolean tick() {
            return false;
        }

        @Override
        public boolean canSave() {
            return false;
        }

        @Override
        public String getInfoString() {
            return "InMemoryChunkProvider(" + chunks.size() + ")";
        }

        @Override
        public void unloadAllChunks() {
            chunks.clear();
        }
    }

    private static final class RealHeadlessWorld extends WorldClient {
        private InMemoryChunkProvider memoryProvider;

        RealHeadlessWorld(String type, long seed) throws ClassNotFoundException {
            super(null, new LevelStorageDummy(), configuration(type, seed), resolveDimension(type));
        }

        InMemoryChunkProvider memoryProvider() {
            return memoryProvider;
        }

        @Override
        protected ChunkProvider createChunkProvider(LevelStorage storage) {
            this.memoryProvider = new InMemoryChunkProvider(this);
            return this.memoryProvider;
        }

        @Override
        protected void getInitialSpawnLocation(Biome biome) {}
    }

    private static Object chunkGen(String type, long seed, int cx, int cz, boolean realProvider) throws Exception {
        WorldType expectedType = resolveWorldType(type);
        WorldClient world = realProvider ? new RealHeadlessWorld(type, seed) : new HeadlessWorld(type, seed);
        if (world.getWorldType() != expectedType) {
            throw new IllegalStateException(
                "World type mismatch for " + type + ": got " + world.getWorldType().getLanguageKey());
        }
        Chunk chunk = world.getWorldType().createChunkGenerator(world).generate(cx, cz);

        // BTA already stores local x fastest, then z, then y in each section.
        ByteBuffer blocks = ByteBuffer.allocate(2 * SIDE * SIDE * HEIGHT).order(ByteOrder.LITTLE_ENDIAN);
        int[] counts = new int[BLOCK_ID_MASK + 1];
        int sectionVolume = SIDE * SIDE * SIDE;
        for (int section = 0; section < HEIGHT / SIDE; section++) {
            short[] ids = chunk.getSection(section).blocks;
            if (ids == null) {
                counts[0] += sectionVolume;
                blocks.position(blocks.position() + Short.BYTES * sectionVolume);
                continue;
            }
            for (short packedBlock : ids) {
                int id = packedBlock & BLOCK_ID_MASK;
                blocks.putShort((short) id);
                counts[id]++;
            }
        }
        Map<String, Object> result = new LinkedHashMap<>();
        result.put("cx", cx);
        result.put("cz", cz);
        result.put("world_type", type);
        result.put("seed", seed);
        result.put("height_map", chunk.heightMap);
        Map<String, int[]> columns = new LinkedHashMap<>();
        for (int[] pos : new int[][] {{0, 0}, {7, 7}, {15, 15}, {3, 12}}) {
            columns.put(pos[0] + "," + pos[1], column(chunk, pos[0], pos[1], HEIGHT));
        }
        result.put("sample_columns", columns);
        Map<String, String> biomes = new LinkedHashMap<>();
        for (int coord : new int[] {0, 8, 15}) {
            int surfaceY = Math.max(0, chunk.getHeightValue(coord, coord) - 1);
            Biome biome = chunk.getBlockBiome(new ChunkTilePos(coord, surfaceY, coord));
            biomes.put(coord + "," + coord, biome.getRegistryKey());
        }
        result.put("biomes_sample", biomes);
        result.put("temperature_map", Arrays.copyOf(chunk.temperature, SIDE));
        result.put("humidity_map", Arrays.copyOf(chunk.humidity, SIDE));
        result.put("non_air_count", SIDE * SIDE * HEIGHT - counts[0]);
        result.put("water_count", counts[Blocks.FLUID_WATER_FLOWING.id()] + counts[Blocks.FLUID_WATER_STILL.id()]);
        result.put("bedrock_count", counts[Blocks.BEDROCK.id()]);
        result.put("stone_count", counts[Blocks.STONE.id()]);
        result.put("dirt_count", counts[Blocks.DIRT.id()]);
        result.put("grass_count", counts[Blocks.GRASS.id()]);
        result.put("blocks_sha256", HexFormat.of().formatHex(
            MessageDigest.getInstance("SHA-256").digest(blocks.array())));
        return result;
    }

    /** Replay the Rust client's exact arrivals in a writable pinned-JAR world. */
    private static Object loadedRegion(String type, long seed, int cx, int cz, int radius,
                                        Path arrivals, Path dump) throws Exception {
        var world = new RealHeadlessWorld(type, seed);
        var provider = world.memoryProvider();
        var arrived = new java.util.HashSet<Long>();
        world.rand.setSeed(seed);
        for (String line : Files.readAllLines(arrivals)) {
            String[] pair = line.split(" ");
            int x = Integer.parseInt(pair[0]), z = Integer.parseInt(pair[1]);
            provider.ensureBaseChunk(x, z);
            if (!arrived.add(packChunkKey(x, z))) throw new IllegalArgumentException("duplicate arrival");
            for (int oz = z - 1; oz <= z + 1; oz++) {
                for (int ox = x - 1; ox <= x + 1; ox++) {
                    boolean ready = true;
                    for (int dz = -1; dz <= 1 && ready; dz++) {
                        for (int dx = -1; dx <= 1; dx++) {
                            if (!arrived.contains(packChunkKey(ox + dx, oz + dz))) { ready = false; break; }
                        }
                    }
                    if (ready) provider.populate(new ChunkPos(ox, oz));
                }
            }
        }
        int interior = radius - 2;
        try (var out = new java.io.BufferedOutputStream(Files.newOutputStream(dump))) {
            for (int z = cz - interior; z <= cz + interior; z++) {
                for (int x = cx - interior; x <= cx + interior; x++) {
                    Chunk chunk = provider.ensureBaseChunk(x, z);
                    if (!chunk.isTerrainPopulated) throw new IllegalStateException("unpopulated interior");
                    for (int y = 0; y < HEIGHT; y++) {
                        for (int lz = 0; lz < SIDE; lz++) {
                            for (int lx = 0; lx < SIDE; lx++) {
                                int id = chunk.getBlockID(lx, y, lz) & BLOCK_ID_MASK;
                                out.write(id);
                                out.write(id >>> 8);
                                out.write(chunk.getSection(y >> 4).getData(lx, y & 15, lz));
                            }
                        }
                    }
                }
            }
        }
        return Map.of("loaded", arrived.size());
    }
    /** FNV-1a over every arrived chunk after each arrival, to locate the first divergent owner. */
    private static Object loadedTrace(String type, long seed, Path arrivals, Path trace, int stop, Path dump)
            throws Exception {
        var world = new RealHeadlessWorld(type, seed);
        var provider = world.memoryProvider();
        var arrived = new java.util.LinkedHashSet<Long>();
        world.rand.setSeed(seed);
        try (var out = Files.newBufferedWriter(trace)) {
            for (String line : Files.readAllLines(arrivals)) {
                String[] pair = line.split(" ");
                int x = Integer.parseInt(pair[0]), z = Integer.parseInt(pair[1]);
                provider.ensureBaseChunk(x, z);
                arrived.add(packChunkKey(x, z));
                for (int oz = z - 1; oz <= z + 1; oz++) {
                    for (int ox = x - 1; ox <= x + 1; ox++) {
                        boolean ready = true;
                        for (int dz = -1; dz <= 1 && ready; dz++) {
                            for (int dx = -1; dx <= 1; dx++) {
                                if (!arrived.contains(packChunkKey(ox + dx, oz + dz))) { ready = false; break; }
                            }
                        }
                        if (ready && !provider.ensureBaseChunk(ox, oz).isTerrainPopulated) {
                            provider.populate(new ChunkPos(ox, oz));
                            out.write("populate " + ox + " " + oz + "\n");
                        }
                    }
                }
                String probe = System.getenv("PROBE_LIGHT");
                if (probe != null) {
                    String[] q = probe.split(",");
                    int px = Integer.parseInt(q[0]), py = Integer.parseInt(q[1]), pz = Integer.parseInt(q[2]);
                    if (arrived.contains(packChunkKey(px >> 4, pz >> 4))) {
                        System.err.println("light step " + x + "," + z + " block=" + world.getBlockId(px, py, pz)
                            + " sky=" + world.getFullBlockLightValue(px, py, pz) + " height=" + world.getHeightValue(px, pz));
                    }
                }
                StringBuilder row = new StringBuilder("arrive " + x + " " + z);
                for (int qz = z - 2; qz <= z + 2; qz++) {
                    for (int qx = x - 2; qx <= x + 2; qx++) {
                        if (!arrived.contains(packChunkKey(qx, qz))) continue;
                        Chunk chunk = provider.ensureBaseChunk(qx, qz);
                        long h = 0xcbf29ce484222325L;
                        for (int y = 0; y < HEIGHT; y++) for (int lz = 0; lz < SIDE; lz++) for (int lx = 0; lx < SIDE; lx++) {
                            int id = chunk.getBlockID(lx, y, lz) & BLOCK_ID_MASK;
                            int data = chunk.getSection(y >> 4).getData(lx, y & 15, lz);
                            for (int b : new int[] {id & 255, id >>> 8, data & 255}) { h ^= b; h *= 0x100000001b3L; }
                        }
                        row.append(" ").append(qx).append(",").append(qz).append("=").append(Long.toHexString(h));
                    }
                }
                out.write(row + "\n");
                if (stop-- == 0) {
                    String center = System.getenv("DUMP_CENTER");
                    if (center != null) {
                        x = Integer.parseInt(center.split(",")[0]);
                        z = Integer.parseInt(center.split(",")[1]);
                    }
                    try (var d = new java.io.BufferedOutputStream(Files.newOutputStream(dump))) {
                        for (int qz = z - 2; qz <= z + 2; qz++) for (int qx = x - 2; qx <= x + 2; qx++) {
                            Chunk chunk = arrived.contains(packChunkKey(qx, qz)) ? provider.ensureBaseChunk(qx, qz) : null;
                            for (int y = 0; y < HEIGHT; y++) for (int lz = 0; lz < SIDE; lz++) for (int lx = 0; lx < SIDE; lx++) {
                                int id = chunk == null ? 0 : chunk.getBlockID(lx, y, lz) & BLOCK_ID_MASK;
                                d.write(id); d.write(id >>> 8);
                                d.write(chunk == null ? 0 : chunk.getSection(y >> 4).getData(lx, y & 15, lz));
                            }
                        }
                    }
                    break;
                }
            }
        }
        return Map.of("loaded", arrived.size());
    }
    private static Object chunkDecorated(String type, long seed, int cx, int cz) throws Exception {
        WorldType expectedType = resolveWorldType(type);
        var world = new RealHeadlessWorld(type, seed);
        if (world.getWorldType() != expectedType) {
            throw new IllegalStateException(
                "World type mismatch for " + type + ": got " + world.getWorldType().getLanguageKey());
        }
        var provider = world.memoryProvider();

        // Pre-generate the 4x4 neighborhood so every owner decorating into (cx, cz) has
        // real base-generated neighbors (matching real BTA 4-corner population).
        for (int x = cx - 1; x <= cx + 2; x++) {
            for (int z = cz - 1; z <= cz + 2; z++) {
                provider.ensureBaseChunk(x, z);
            }
        }
        // Populate the 4 owner chunks whose +8..+23 offsets overlap (cx, cz).
        int[][] owners = new int[][] {{cx - 1, cz - 1}, {cx, cz - 1}, {cx - 1, cz}, {cx, cz}};
        world.rand.setSeed(seed); // Seed the independent fluid and fire callback RNG.
        for (int[] owner : owners) {
            provider.populate(new ChunkPos(owner[0], owner[1]));
        }

        Chunk chunk = provider.ensureBaseChunk(cx, cz);
        ByteBuffer blocks = ByteBuffer.allocate(2 * SIDE * SIDE * HEIGHT).order(ByteOrder.LITTLE_ENDIAN);
        ByteBuffer metas = ByteBuffer.allocate(SIDE * SIDE * HEIGHT);
        int[] counts = new int[BLOCK_ID_MASK + 1];
        int sectionVolume = SIDE * SIDE * SIDE;

        for (int s = 0; s < HEIGHT / SIDE; s++) {
            ChunkSection sec = chunk.getSection(s);
            short[] ids = sec.blocks;
            if (ids == null) {
                counts[0] += sectionVolume;
                blocks.position(blocks.position() + Short.BYTES * sectionVolume);
                metas.position(metas.position() + sectionVolume);
                continue;
            }
            for (int i = 0; i < sectionVolume; i++) {
                int id = ids[i] & BLOCK_ID_MASK;
                blocks.putShort((short) id);
                counts[id]++;
                int lx = i & 15;
                int lz = (i >>> 4) & 15;
                int ly = (i >>> 8) & 15;
                metas.put((byte) (sec.getData(lx, ly, lz) & 0xff));
            }
        }

        Map<String, Integer> featureCounts = new LinkedHashMap<>();
        String[] categories = new String[] {
            "logs", "leaves", "sugarcane", "flowers", "tallgrass", "mushrooms",
            "cacti", "pumpkins", "coal_ore", "iron_ore", "gold_ore", "redstone_ore",
            "diamond_ore", "lapis_ore", "chests", "spawners", "cobble", "mossy_cobble",
            "ice", "snow_layer", "clay", "sand", "gravel", "nether_ore"
        };
        for (String cat : categories) {
            featureCounts.put(cat, 0);
        }

        for (int id = 1; id < counts.length; id++) {
            int c = counts[id];
            if (c == 0) {
                continue;
            }
            Block<?> block = id < Blocks.blocksList.length ? Blocks.blocksList[id] : null;
            if (block == null) {
                continue;
            }
            String key = block.getKey();
            if (key.contains("log.")) {
                addCount(featureCounts, "logs", c);
            } else if (key.contains("leaves.")) {
                addCount(featureCounts, "leaves", c);
            } else if (key.contains("sugarcane")) {
                addCount(featureCounts, "sugarcane", c);
            } else if (key.contains("flower.")) {
                addCount(featureCounts, "flowers", c);
            } else if (key.contains("tallgrass") || key.contains("spinifex") || key.contains("fern")) {
                addCount(featureCounts, "tallgrass", c);
            } else if (key.contains("mushroom.")) {
                addCount(featureCounts, "mushrooms", c);
            } else if (key.contains("cactus")) {
                addCount(featureCounts, "cacti", c);
            } else if (key.contains("pumpkin")) {
                addCount(featureCounts, "pumpkins", c);
            } else if (key.contains("ore.coal.")) {
                addCount(featureCounts, "coal_ore", c);
            } else if (key.contains("ore.iron.")) {
                addCount(featureCounts, "iron_ore", c);
            } else if (key.contains("ore.gold.")) {
                addCount(featureCounts, "gold_ore", c);
            } else if (key.contains("ore.redstone.")) {
                addCount(featureCounts, "redstone_ore", c);
            } else if (key.contains("ore.diamond.")) {
                addCount(featureCounts, "diamond_ore", c);
            } else if (key.contains("ore.lapis.")) {
                addCount(featureCounts, "lapis_ore", c);
            } else if (key.contains("ore.nethercoal")) {
                addCount(featureCounts, "nether_ore", c);
            } else if (key.contains("chest.")) {
                addCount(featureCounts, "chests", c);
            } else if (key.contains("mobspawner")) {
                addCount(featureCounts, "spawners", c);
            } else if (key.contains("cobble.") && key.contains("mossy")) {
                addCount(featureCounts, "mossy_cobble", c);
            } else if (key.contains("cobble.")) {
                addCount(featureCounts, "cobble", c);
            } else if (key.endsWith(".ice") || key.contains(".permaice")) {
                addCount(featureCounts, "ice", c);
            } else if (key.contains("layer.snow")) {
                addCount(featureCounts, "snow_layer", c);
            } else if (key.endsWith(".clay")) {
                addCount(featureCounts, "clay", c);
            } else if (key.endsWith(".sand")) {
                addCount(featureCounts, "sand", c);
            } else if (key.endsWith(".gravel")) {
                addCount(featureCounts, "gravel", c);
            }
        }

        List<int[]> logColumns = new ArrayList<>();
        List<int[]> sugarcaneColumns = new ArrayList<>();
        for (int lx = 0; lx < SIDE; lx++) {
            for (int lz = 0; lz < SIDE; lz++) {
                int logBase = -1, logTop = -1, logId = 0;
                int caneBase = -1, caneCount = 0;
                for (int y = 0; y < HEIGHT; y++) {
                    int id = chunk.getBlockID(lx, y, lz) & BLOCK_ID_MASK;
                    if (id == 0 || id >= Blocks.blocksList.length || Blocks.blocksList[id] == null) {
                        continue;
                    }
                    String key = Blocks.blocksList[id].getKey();
                    if (key.contains("log.")) {
                        if (logBase < 0) {
                            logBase = y;
                            logId = id;
                        }
                        logTop = y;
                    } else if (key.contains("sugarcane")) {
                        if (caneBase < 0) {
                            caneBase = y;
                        }
                        caneCount++;
                    }
                }
                if (logBase >= 0) {
                    logColumns.add(new int[] {lx, lz, logBase, logTop, logId});
                }
                if (caneBase >= 0) {
                    sugarcaneColumns.add(new int[] {lx, lz, caneBase, caneCount});
                }
            }
        }

        Map<String, Object> result = new LinkedHashMap<>();
        result.put("cx", cx);
        result.put("cz", cz);
        result.put("world_type", type);
        result.put("seed", seed);
        result.put("height_map", chunk.heightMap);
        result.put("non_air_count", SIDE * SIDE * HEIGHT - counts[0]);
        result.put("water_count", counts[Blocks.FLUID_WATER_FLOWING.id()] + counts[Blocks.FLUID_WATER_STILL.id()]);
        result.put("lava_count", counts[Blocks.FLUID_LAVA_FLOWING.id()] + counts[Blocks.FLUID_LAVA_STILL.id()]);
        result.put("bedrock_count", counts[Blocks.BEDROCK.id()]);
        result.put("stone_count", counts[Blocks.STONE.id()]);
        result.put("dirt_count", counts[Blocks.DIRT.id()]);
        result.put("grass_count", counts[Blocks.GRASS.id()]);
        result.put("netherrack_count", counts[Blocks.NETHERRACK.id()]);
        result.put("soul_sand_count", counts[Blocks.SOULSAND.id()]);
        result.put("glowstone_count", counts[Blocks.GLOWSTONE.id()]);
        result.put("feature_counts", featureCounts);
        result.put("log_columns", logColumns);
        result.put("sugarcane_columns", sugarcaneColumns);
        result.put("tile_entity_count", chunk.tileEntityMap.size());
        result.put("blocks_sha256", HexFormat.of().formatHex(
            MessageDigest.getInstance("SHA-256").digest(blocks.array())));
        result.put("meta_sha256", HexFormat.of().formatHex(
            MessageDigest.getInstance("SHA-256").digest(metas.array())));
        return result;
    }

    private static void addCount(Map<String, Integer> map, String key, int delta) {
        map.put(key, map.getOrDefault(key, 0) + delta);
    }

    private static final class FixedCamera implements ICamera {
        private final double x, y, z;

        FixedCamera(double x, double y, double z) {
            this.x = x;
            this.y = y;
            this.z = z;
        }

        @Override public void tick() {}
        @Override public void applyGlTransformations() {}
        @Override public boolean showPlayer() { return false; }
        @Override public double getX(float pt) { return x; }
        @Override public double getY(float pt) { return y; }
        @Override public double getZ(float pt) { return z; }
        @Override public double getXRot(float pt) { return 0.0; }
        @Override public double getYRot(float pt) { return 0.0; }
        @Override public double getFov() { return 70.0; }
        @Override public CameraFrustum getFrustum() { return null; }
    }

    private static Object atmosphere(String type, long seed, long worldTime, double x, double y, double z)
        throws Exception {
        bootstrapCore();
        if (Colorizers.sky == null) {
            Colorizers.registerColorizers();
        }
        WorldType expectedType = resolveWorldType(type);
        var world = new RealHeadlessWorld(type, seed);
        if (world.getWorldType() != expectedType) {
            throw new IllegalStateException(
                "World type mismatch for " + type + ": got " + world.getWorldType().getLanguageKey());
        }
        world.setWorldTime(worldTime);
        world.updateSkyBrightness();
        WorldType wt = world.getWorldType();
        WorldTypeFX fx = WorldTypeFXDispatcher.getInstance().getDispatch(wt);
        FixedCamera cam = new FixedCamera(x, y, z);

        float celestialAngle = world.getCelestialAngle(0f);
        int skyDarken = wt.getSkyDarken(world, worldTime, 0f);
        float starBrightness = world.getStarBrightness(0f);
        float timeOfDay = wt.getTimeOfDay(world, worldTime, 0f);

        Vector3fc sky = world.getSkyColor(cam, 0f);
        Vector3fc fog = world.getFogColor(cam, 0f);
        float[] sunrise = fx.getSunriseColor(celestialAngle, 0f);

        TilePos tilePos = new TilePos((int) Math.floor(x), (int) Math.floor(y), (int) Math.floor(z));
        Biome biome = world.getBiomeProvider().getBiome(tilePos.x, tilePos.y, tilePos.z);
        double temperature = world.getBlockTemperature(tilePos);
        double humidity = world.getBlockHumidity(tilePos);

        SeasonManager sm = world.getSeasonManager();
        Season currentSeason = sm != null ? sm.getCurrentSeason() : null;
        Weather defaultWeather = wt.getDefaultWeather();

        Map<String, Object> result = new LinkedHashMap<>();
        result.put("world_type", type);
        result.put("dimension", world.dimension.id);
        result.put("seed", seed);
        result.put("world_time", worldTime);
        result.put("x", x);
        result.put("y", y);
        result.put("z", z);
        result.put("min_y", wt.getMinY(world));
        result.put("max_y", wt.getMaxY(world));
        result.put("ocean_y", wt.getOceanY());
        result.put("has_ceiling", wt.hasCeiling());
        result.put("has_floor", wt.hasFloor());
        result.put("has_sky", fx.hasSky());
        result.put("has_clouds", fx.hasClouds());
        result.put("has_ground", fx.hasGround());
        result.put("cloud_height", (double) fx.getCloudHeight(world));
        result.put("celestial_angle", (double) celestialAngle);
        result.put("time_of_day", (double) timeOfDay);
        result.put("sky_darken", skyDarken);
        result.put("star_brightness", (double) starBrightness);
        result.put("sky_color", new double[] {sky.x(), sky.y(), sky.z()});
        result.put("fog_color", new double[] {fog.x(), fog.y(), fog.z()});
        result.put("sunrise_color", sunrise == null ? null : new double[] {
            sunrise[0], sunrise[1], sunrise[2], sunrise[3]
        });
        result.put("biome", biome != null ? biome.getRegistryKey() : null);
        result.put("temperature", temperature);
        result.put("humidity", humidity);
        result.put("season", currentSeason != null ? currentSeason.getId() : null);
        result.put("season_progress", sm != null ? (double) sm.getSeasonProgress() : null);
        result.put("day_in_season", sm != null ? sm.getDayInSeason() : null);
        result.put("season_modifier", sm != null ? (double) sm.getSeasonModifier() : null);
        result.put("default_weather", defaultWeather != null ? defaultWeather.getLanguageKey() : null);
        return result;
    }

    private static Object registrySummary() throws Exception {
        bootstrapExtended();

        int blockCount = 0;
        for (Block<?> b : Blocks.blocksList) {
            if (b != null) {
                blockCount++;
            }
        }
        int itemCount = 0;
        for (Item item : Item.itemsList) {
            if (item != null) {
                itemCount++;
            }
        }

        List<String> biomes = new ArrayList<>(Registries.BIOMES.keySet());
        Collections.sort(biomes);

        Map<String, Object> worldTypes = new TreeMap<>();
        for (String key : Registries.WORLD_TYPES.keySet()) {
            WorldType wt = Registries.WORLD_TYPES.getItem(key);
            if (wt == null) {
                continue;
            }
            Map<String, Object> info = new LinkedHashMap<>();
            info.put("language_key", wt.getLanguageKey());
            info.put("ocean_y", wt.getOceanY());
            info.put("has_ceiling", wt.hasCeiling());
            info.put("has_floor", wt.hasFloor());
            info.put("day_night_ticks", wt.getDayNightCycleTicks());
            info.put("default_weather", wt.getDefaultWeather() != null ? wt.getDefaultWeather().getLanguageKey() : null);
            worldTypes.put(key, info);
        }

        List<String> weathers = new ArrayList<>();
        for (Weather w : Weathers.WEATHERS) {
            if (w != null) {
                weathers.add(w.getLanguageKey());
            }
        }

        List<String> achievements = new ArrayList<>();
        if (Achievements.achievementList != null) {
            for (Achievement a : Achievements.achievementList) {
                if (a != null) {
                    achievements.add(a.statId != null ? a.statId.toString() : a.getStatKey());
                }
            }
        }
        Collections.sort(achievements);

        List<String> entities = new ArrayList<>();
        for (var entry : EntityDispatcher.getInstance().entries) {
            entities.add(entry.namespaceID != null ? entry.namespaceID.toString() : entry.stringID);
        }
        Collections.sort(entities);

        Map<String, Object> result = new LinkedHashMap<>();
        result.put("block_count", blockCount);
        result.put("highest_block_id", Blocks.highestBlockId);
        result.put("item_count", itemCount);
        result.put("highest_item_id", Item.highestItemId);
        result.put("biome_count", biomes.size());
        result.put("biomes", biomes);
        result.put("world_type_count", worldTypes.size());
        result.put("world_types", worldTypes);
        result.put("weather_count", weathers.size());
        result.put("weathers", weathers);
        result.put("workbench_recipe_count", Registries.RECIPES.getAllCraftingRecipes().size());
        result.put("furnace_recipe_count", Registries.RECIPES.getAllFurnaceRecipes().size());
        result.put("blast_furnace_recipe_count", Registries.RECIPES.getAllBlastFurnaceRecipes().size());
        result.put("trommel_recipe_count", Registries.RECIPES.getAllTrommelRecipes().size());
        result.put("achievement_count", achievements.size());
        result.put("achievements", achievements);
        result.put("entity_count", entities.size());
        result.put("entities", entities);
        return result;
    }

    private static int[] column(Chunk chunk, int x, int z, int height) {
        int[] result = new int[height];
        for (int y = 0; y < height; y++) {
            result[y] = chunk.getBlockId(new ChunkTilePos(x, y, z));
        }
        return result;
    }

    private static final class HeadlessLightmap extends LightmapHelper {
        HeadlessLightmap() {
            super(null, null);
        }

        // These virtual calls in the BTA constructor are the two GPU operations.
        @Override
        public void setLightmapTextureData(int[] data) {}

        @Override
        public void enableLightmapRendering() {}
    }

    private static Object lightmap(int skyDarken, float ambient, float gamma, boolean colorized)
        throws Exception {
        if (skyDarken < 0 || skyDarken > 15 || !Float.isFinite(ambient) || !Float.isFinite(gamma)
            || ambient < 0 || ambient > 1) {
            throw new IllegalArgumentException("Expected sky darken 0..15, ambient 0..1, and finite gamma");
        }
        var world = new HeadlessWorld("overworld.default", 0);
        world.skyDarken = skyDarken;
        world.ambient = ambient;
        var helper = new HeadlessLightmap();
        // Both BTA implementations pass (brightness setting - 0.5) to applyGamma.
        GameSettings.BRIGHTNESS.value = gamma + 0.5f;
        GameSettings.AMBIENT_OCCLUSION.value = false;
        if (colorized) {
            helper.generateColorizedLightmap(world, 0);
        } else {
            helper.generateGrayLightmap(world, 0);
        }
        var field = LightmapHelper.class.getDeclaredField("lightmapData");
        field.setAccessible(true);
        int[] argb = (int[]) field.get(helper);
        int[][][] rgb = new int[SIDE][SIDE][3];
        for (int i = 0; i < argb.length; i++) {
            rgb[i / SIDE][i % SIDE] = new int[] {argb[i] >>> 16 & 255, argb[i] >>> 8 & 255, argb[i] & 255};
        }
        return Map.of("sky_darken", skyDarken, "ambient", (double) ambient, "gamma", (double) gamma,
            "colorized", colorized, "rgb", rgb);
    }

    private static Object chunkRead(Path path, int cx, int cz) throws Exception {
        // RegionFile opens in read/write mode and can rewrite the file during construction.
        Path copy = Files.createTempFile("bta-oracle-region-", ".mcr");
        CompoundTag level;
        try {
            Files.copy(path, copy, StandardCopyOption.REPLACE_EXISTING);
            RegionFile region = new RegionFile(copy.toFile());
            try (var stream = region.getChunkDataInputStream(cx & 31, cz & 31)) {
                if (stream == null) {
                    throw new IOException("Chunk (" + cx + ", " + cz + ") is missing from " + path);
                }
                level = NbtIo.read(stream).getCompound("Level");
            } finally {
                region.close();
            }
        } finally {
            Files.deleteIfExists(copy);
        }

        var world = new HeadlessWorld("overworld.default", 0);
        int version = level.getIntegerOrDefault("Version", -1);
        var readerFactory = ChunkLoaderLegacy.class.getDeclaredMethod(
            "getChunkReaderByVersion", CompoundTag.class, int.class);
        readerFactory.setAccessible(true);
        ChunkReader reader = (ChunkReader) readerFactory.invoke(null, level, version);
        if (reader.getX() != cx || reader.getZ() != cz) {
            throw new IOException("Chunk coordinates in " + path + " are (" + reader.getX() + ", "
                + reader.getZ() + "), expected (" + cx + ", " + cz + ")");
        }
        Chunk chunk = ChunkLoaderLegacy.loadChunkIntoWorldFromCompound(world, level);
        int nonAir = 0;
        for (int section = 0; section < HEIGHT / SIDE; section++) {
            short[] blocks = chunk.getSection(section).blocks;
            if (blocks == null) {
                continue;
            }
            for (short block : blocks) {
                if ((block & BLOCK_ID_MASK) != 0) {
                    nonAir++;
                }
            }
        }
        Map<Integer, String> registry = reader.getBiomeRegistry();
        return Map.of("cx", cx, "cz", cz, "version", version,
            "height_map", Arrays.copyOf(chunk.heightMap, SIDE), "blocks_0_0", column(chunk, 0, 0, SIDE),
            "biome_registry", registry == null ? Map.of() : new TreeMap<>(registry), "non_air_count", nonAir);
    }
}
