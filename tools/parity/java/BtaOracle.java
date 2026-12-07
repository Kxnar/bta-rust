import com.google.gson.Gson;
import com.mojang.nbt.NbtIo;
import com.mojang.nbt.tags.CompoundTag;
import net.minecraft.client.option.GameSettings;
import net.minecraft.client.render.LightmapHelper;
import net.minecraft.client.world.WorldClient;
import net.minecraft.core.block.Blocks;
import net.minecraft.core.world.Dimension;
import net.minecraft.core.world.biome.Biome;
import net.minecraft.core.world.biome.provider.BiomeProvider;
import net.minecraft.core.world.chunk.Chunk;
import net.minecraft.core.world.chunk.ChunkLoaderLegacy;
import net.minecraft.core.world.chunk.provider.ChunkProvider;
import net.minecraft.core.world.chunk.reader.ChunkReader;
import net.minecraft.core.world.noise.FractalNoise3D;
import net.minecraft.core.world.noise.ImprovedPerlinNoise;
import net.minecraft.core.world.noise.SimplexNoise;
import net.minecraft.core.world.pos.ChunkTilePos;
import net.minecraft.core.world.save.LevelStorage;
import net.minecraft.core.world.save.LevelStorageDummy;
import net.minecraft.core.world.save.mcregion.RegionFile;
import net.minecraft.core.world.settings.WorldConfiguration;
import net.minecraft.core.world.type.WorldType;
import net.minecraft.core.world.type.WorldTypeGroups;
import net.minecraft.core.world.type.WorldTypes;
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
import java.util.HexFormat;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Random;
import java.util.TreeMap;

public final class BtaOracle {
    private static final int SIDE = 16;
    private static final int HEIGHT = 256;
    // ChunkSection.getBlockId strips the upper two bits in BTA 8.0.1.
    private static final int BLOCK_ID_MASK = 0x3fff;

    public static void main(String[] args) throws Exception {
        PrintStream jsonOut = System.out;
        // BTA initialization and logging may write to stdout. Reserve it for JSON.
        System.setOut(System.err);
        if (args.length == 0) {
            throw new IllegalArgumentException("Expected rng, noise, chunk-gen, lightmap, or chunk-read");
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
                    Integer.parseInt(args[3]), Integer.parseInt(args[4]));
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
            default -> throw new IllegalArgumentException("Unknown command: " + args[0]);
        };
        jsonOut.println(new Gson().toJson(result));
    }

    private static void requireArgs(String[] args, int count) {
        if (args.length != count + 1) {
            throw new IllegalArgumentException(args[0] + " requires " + count + " arguments");
        }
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
        // Initialize the same core registries as the seed viewer bundled in BTA 8.0.1.
        Class.forName("org.useless.seedviewer.bta.BTAChunkProvider");
        WorldType worldType = switch (type) {
            case "overworld.default" -> WorldTypes.OVERWORLD_DEFAULT;
            case "overworld.extended" -> WorldTypes.OVERWORLD_EXTENDED;
            case "flat" -> WorldTypes.FLAT;
            default -> throw new IllegalArgumentException("Unsupported world type: " + type);
        };
        WorldConfiguration config = new WorldConfiguration();
        config.setNumericSeed(seed);
        config.setWorldTypeGroup(new WorldTypeGroups.Group(worldType));
        return config;
    }

    private static final class HeadlessWorld extends WorldClient {
        private float ambient;

        HeadlessWorld(String type, long seed) throws ClassNotFoundException {
            super(null, new LevelStorageDummy(), configuration(type, seed), Dimension.OVERWORLD);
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

    private static Object chunkGen(String type, long seed, int cx, int cz) throws Exception {
        var world = new HeadlessWorld(type, seed);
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
