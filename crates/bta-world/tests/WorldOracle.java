import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.HashMap;
import java.util.Map;
import net.minecraft.client.render.worldtype.WorldTypeFXDispatcher;
import net.minecraft.client.world.WorldClient;
import net.minecraft.core.block.Blocks;
import net.minecraft.core.world.Dimension;
import net.minecraft.core.world.biome.Biome;
import net.minecraft.core.world.chunk.Chunk;
import net.minecraft.core.world.chunk.provider.ChunkProvider;
import net.minecraft.core.world.pos.ChunkPosc;
import net.minecraft.core.world.pos.TilePos;
import net.minecraft.core.world.save.LevelStorage;
import net.minecraft.core.world.save.LevelStorageDummy;
import net.minecraft.core.world.settings.WorldConfiguration;
import net.minecraft.core.world.type.WorldTypeGroups;
import net.minecraft.core.world.type.WorldTypes;
import net.minecraft.core.world.weather.Weathers;
import org.useless.seedviewer.bta.worldloader.ChunkLoaderEmpty;

/** Run the installed game's generator against real, writable neighboring chunks. */
class WorldOracle {
    static long scheduledDelay;
    record Pos(int x, int z) {}
    static final class Camera implements net.minecraft.client.render.camera.ICamera {
        public void tick() {}
        public void applyGlTransformations() {}
        public boolean showPlayer() {
            return false;
        }
        public double getX(float dt) {
            return 0.5;
        }
        double y = 220.5;
        public double getY(float dt) {
            return y;
        }
        public double getZ(float dt) {
            return 0.5;
        }
        public double getXRot(float dt) {
            return 0;
        }
        public double getYRot(float dt) {
            return 0;
        }
        public double getFov() {
            return 70;
        }
        public net.minecraft.client.render.culling.CameraFrustum getFrustum() {
            return null;
        }
    }

    public static void main(String[] args) throws Exception {
        var output = System.out;
        System.setOut(System.err);
        for (int i = 0, start = 0; i <= args.length; i++) {
            if (i == args.length || args[i].equals("--")) {
                run(java.util.Arrays.copyOfRange(args, start, i), output);
                output.flush();
                start = i + 1;
            }
        }
    }
    static void run(String[] args, java.io.PrintStream output) throws Exception {
        Class.forName("org.useless.seedviewer.bta.BTAChunkProvider");
        var type = (net.minecraft.core.world.type.WorldType) WorldTypes.class.getField(args[1]).get(null);
        var dimension = (args[1].startsWith("NETHER_")) ? Dimension.NETHER : Dimension.OVERWORLD;
        var config = new WorldConfiguration();
        config.setNumericSeed(Long.parseLong(args[2]));
        config.setWorldTypeGroup(new WorldTypeGroups.Group(type).with(dimension, type));
        Map<Pos, Chunk> loaded = new HashMap<>();
        boolean streamedDungeon = args[0].equals("streamed_dungeon");
        var streamedGenerator = new net.minecraft.core.world.generate.chunk.ChunkGenerator[1];
        var strike = new int[3];
        var spawned = new java.util.ArrayList<net.minecraft.core.entity.Entity>();
        var oreDust = new java.util.ArrayList<String>();
        var world = new WorldClient(null, new LevelStorageDummy(), config, dimension) {
            @Override
            public float getAmbientBrightness(float dt) {
                return args[0].equals("world_lightmap") ? 0.65f : super.getAmbientBrightness(dt);
            }
            @Override
            public boolean entityJoinedWorld(net.minecraft.core.entity.Entity entity) {
                if (args[0].equals("edges") || args[0].equals("survival")) {
                    spawned.add(entity);
                    return true;
                }
                return super.entityJoinedWorld(entity);
            }
            @Override
            public boolean addWeatherEffect(net.minecraft.core.entity.Entity bolt) {
                strike[0] = (int) bolt.x;
                strike[1] = (int) bolt.y;
                strike[2] = (int) bolt.z;
                return true;
            }
            @Override
            public void scheduleBlockUpdate(
                net.minecraft.core.world.pos.TilePosc pos, net.minecraft.core.block.Block<?> b, long delay) {
                if (args[0].equals("gameplay") || args[0].equals("edges") || args[0].equals("redstone_ore"))
                    scheduledDelay = delay;
                else
                    super.scheduleBlockUpdate(pos, b, delay);
            }
            @Override
            public void spawnParticle(String key, double x, double y, double z,
                                      double dx, double dy, double dz, int data, boolean serverSided) {
                if (args[0].equals("redstone_ore") && key.equals("reddust")) {
                    if (data != 10 || dx != 0 || dy != 0 || dz != 0 || serverSided)
                        throw new AssertionError("Unexpected redstone dust parameters");
                    oreDust.add(String.format("%016x %016x %016x", Double.doubleToLongBits(x),
                        Double.doubleToLongBits(y), Double.doubleToLongBits(z)));
                } else {
                    super.spawnParticle(key, x, y, z, dx, dy, dz, data, serverSided);
                }
            }
            @Override
            protected void getInitialSpawnLocation(Biome biome) {}
            @Override
            protected ChunkProvider createChunkProvider(LevelStorage unused) {
                return new ChunkLoaderEmpty(this) {
                    @Override
                    public boolean isChunkLoaded(ChunkPosc pos) {
                        return loaded.containsKey(new Pos(pos.x(), pos.z()));
                    }
                    @Override
                    public Chunk provideChunk(ChunkPosc pos, boolean load) {
                        var key = new Pos(pos.x(), pos.z());
                        var chunk = loaded.get(key);
                        // World.getChunk requests load=true while labyrinth branches inspect
                        // terrain beyond the already arrived neighborhood.
                        if (chunk == null && load && streamedDungeon && streamedGenerator[0] != null) {
                            chunk = streamedGenerator[0].generate(key.x(), key.z());
                            loaded.put(key, chunk);
                        }
                        return chunk != null ? chunk : blankChunk;
                    }
                    @Override
                    public Chunk prepareChunk(ChunkPosc pos, boolean load) {
                        return provideChunk(pos, load);
                    }
                };
            }
        };
        if (world.getWorldType() != type)
            throw new AssertionError("wrong world type");
        if (args[0].equals("catalog")) {
            loaded.put(new Pos(0, 0), new Chunk(world, 0, 0));
            var player = new net.minecraft.core.entity.player.Player(world) {
                public void animate4() {}
                public void sendMessage(boolean b, net.minecraft.core.net.command.TextFormatting.Base f, String s) {}
                public void sendMessageTranslated(boolean b, net.minecraft.core.net.command.TextFormatting.Base f,
                                                  String s, String... args) {}
            };
            player.setGamemodeOnLogin(net.minecraft.core.player.gamemode.Gamemodes.CREATIVE);
            for (var block : Blocks.blocksList) {
                if (block == null) continue;
                output.printf("N %d %s%n", block.id(), net.minecraft.core.block.BlockLogicNote.Instrument.getInstrumentFromBlock(block).soundKey());
                for (int meta : new int[] {0, 1, 7, 16, 32, 64}) {
                    player.inventory.setItem(0, null);
                    world.setBlockAndMetadataRaw(8, 80, 8, block.id(), meta);
                    player.pickBlock(8, 80, 8, false);
                    var stack = player.inventory.getCurrentItem();
                    output.printf("B %d %d %d %d%n", block.id(), meta,
                        stack == null ? -1 : stack.itemID, stack == null ? 0 : stack.getMetadata());
                }
            }
            // Use each non-air item on the top of a clean grass platform.
            // A false return permits a second (air-use) action in the client.
            player.setGamemodeOnLogin(net.minecraft.core.player.gamemode.Gamemodes.SURVIVAL);
            world.isClientSide = false;
            player.setPos(8.5, 81, 6.5);
            player.yRot = 0;
            player.xRot = 40;
            player.placementModeOverride = net.minecraft.core.enums.PlacementMode.DEFAULT;
            var pos = new TilePos(8, 80, 8);
            for (int id = 0; id <= net.minecraft.core.item.Item.highestItemId; id++) {
                if (net.minecraft.core.item.Item.itemsList[id] == null) continue;
                var stack = new net.minecraft.core.item.ItemStack(id, 1, 0);
                output.printf("I %d %d%n", id, stack.getMaxStackSize());
                if (id == 0) continue;
                loaded.put(new Pos(0, 0), new Chunk(world, 0, 0));
                for (int z = 7; z <= 9; z++)
                    world.setBlockAndMetadataRaw(8, 80, z, Blocks.GRASS.id(), 0);
                player.inventory.setItem(0, stack);
                boolean used = stack.useItemOnBlock(player, world, pos, net.minecraft.core.util.helper.Side.TOP,
                                                    0.5, 0.45);
                output.printf("U %d %b %d %d %d %d %d%n", id, used, world.getBlockId(8, 80, 8),
                    world.getBlockId(8, 81, 8), world.getBlockMetadata(8, 81, 8), stack.stackSize,
                    stack.getMetadata());
            }
            return;
        }
        if (args[0].equals("tiles")) {
            tiles(output);
            return;
        }
        if (args[0].equals("carry")) {
            net.minecraft.core.block.entity.TileEntityDispatcher.init();
            var chest = new net.minecraft.core.block.entity.TileEntityChest();
            chest.tilePos.set(4, 7, 6);
            for (int i = 0; i < chest.getContainerSize(); i++) {
                var stack = new net.minecraft.core.item.ItemStack(10, i + 1, i);
                stack.setCustomName("Slot " + i);
                chest.setItem(i, stack);
            }
            var holder = new net.minecraft.core.entity.EntityItem(world);
            var carried = chest.getCarriedEntry(world, holder, Blocks.CHEST_PLANKS_OAK_PAINTED, 0xb3);
            var tag = new com.mojang.nbt.tags.CompoundTag();
            carried.writeToNBT(tag);
            com.mojang.nbt.NbtIo.write(tag, new java.io.DataOutputStream(output));
            return;
        }
        if (args[0].equals("world_lightmap")) {
            lightmap(world, output);
            return;
        }
        if (args[0].equals("redstone_ore")) {
            loaded.put(new Pos(0, 0), new Chunk(world, 0, 0));
            world.isClientSide = false;
            var player = new net.minecraft.core.entity.player.Player(world) {
                public void animate4() {}
                public void sendMessage(boolean b, net.minecraft.core.net.command.TextFormatting.Base f, String s) {}
                public void sendMessageTranslated(boolean b, net.minecraft.core.net.command.TextFormatting.Base f,
                                                  String s, String... args) {}
            };
            var pos = new TilePos(8, 80, 8);
            world.setBlockAndMetadataRaw(9, 80, 8, Blocks.STONE.id(), 0);
            for (int id = 390; id <= 394; id++) {
                world.setBlockAndMetadataRaw(8, 80, 8, id, 7);
                world.rand.setSeed(0);
                var ore = Blocks.getBlock(id);
                if (ore.onInteracted(world, pos, player, net.minecraft.core.util.helper.Side.TOP, 0.5, 0.5))
                    throw new AssertionError("Redstone ore consumed interaction");
                oreDust.forEach(output::println);
                oreDust.clear();
                var glowing = world.getBlockType(pos);
                output.printf("%d %d %b %b %d%n", glowing.id(), world.getBlockData(pos),
                    glowing.isEmittingSignal(world, pos, net.minecraft.core.util.helper.Side.TOP),
                    glowing.isEmittingDirectSignal(world, pos, net.minecraft.core.util.helper.Side.TOP),
                    scheduledDelay);
                scheduledDelay = -1;
                glowing.onEntityWalking(world, 8, 80, 8, player);
                if (scheduledDelay != -1)
                    throw new AssertionError("Walking on glowing ore scheduled a second update");
                output.println(oreDust.size());
                oreDust.clear();
                glowing.updateTick(world, pos, world.rand, false);
                output.println(world.getBlockId(8, 80, 8));
            }
            return;
        }
        if (args[0].equals("cactus_mob_contact")) {
            loaded.put(new Pos(0, 0), new Chunk(world, 0, 0));
            world.isClientSide = false;
            world.setBlockAndMetadata(8, 79, 8, Blocks.SAND.id(), 0);
            world.setBlockAndMetadata(8, 80, 8, Blocks.CACTUS.id(), 0);
            for (var mob : new net.minecraft.core.entity.Mob[] {
                    new net.minecraft.core.entity.animal.MobCow(world),
                    new net.minecraft.core.entity.monster.MobZombie(world),
                    new net.minecraft.core.entity.animal.MobSquid(world),
                    new net.minecraft.core.entity.animal.MobButterfly(world)}) {
                int start = mob.getHealth();
                mob.setPos(7, 80, 8.5);
                double halfWidth = (mob.bb.maxX() - mob.bb.minX()) / 2;
                mob.setPos(8 - halfWidth + 0.0005, 80, 8.5);
                mob.move(0, 0, 0);
                output.printf("%d", start - mob.getHealth());
                mob.move(0.2, 0, 0);
                output.printf(" %d", start - mob.getHealth());
                if (mob instanceof net.minecraft.core.entity.animal.MobSquid) {
                    for (int tick = 1; tick <= 10; tick++) {
                        mob.baseTick();
                        mob.move(0, 0, 0);
                        if (tick >= 9)
                            output.printf(" %d", start - mob.getHealth());
                    }
                }
                output.println();
            }
            return;
        }
        if (args[0].equals("survival") || args[0].equals("lifecycle")) {
            loaded.put(new Pos(0, 0), new Chunk(world, 0, 0));
            survival(world, output, spawned, args[0].equals("lifecycle"));
            return;
        }
        if (args[0].equals("score_clump")) {
            var chunk = new Chunk(world, 0, 0);
            loaded.put(new Pos(0, 0), chunk);
            var score = net.minecraft.core.entity.Mob.class.getDeclaredField("scoreValue");
            score.setAccessible(true);
            for (String name :
                 ("monster.MobZombie monster.MobZombieArmored monster.MobZombiePig monster.MobCreeper "
                  +
                  "monster.MobSkeleton monster.MobSpider monster.MobGiant monster.MobSlime monster.MobGhast "
                  + "monster.MobSnowman monster.MobScorpion animal.MobPig animal.MobSheep animal.MobCow "
                  + "animal.MobChicken animal.MobSquid animal.MobWolf animal.MobFireflyCluster " +
                    "animal.MobButterfly animal.MobDeer")
                     .split(" ")) {
                var actor = Class.forName("net.minecraft.core.entity." + name)
                                .getConstructor(net.minecraft.core.world.World.class)
                                .newInstance(world);
                output.println(score.getInt(actor));
            }
            var a = new net.minecraft.core.entity.EntityItem(
                world, 8, 80, 8, new net.minecraft.core.item.ItemStack(16388, 3, 0));
            var b = new net.minecraft.core.entity.EntityItem(
                world, 8.2, 80, 8, new net.minecraft.core.item.ItemStack(16388, 2, 0));
            chunk.addEntity(a);
            chunk.addEntity(b);
            a.clumpToNearbyStack();
            output.printf("%d %d%n", a.item.stackSize, b.item.stackSize);
            return;
        }
        if (args[0].equals("properties")) {
            world.setWorldTime(23500L);
            var fx = WorldTypeFXDispatcher.getInstance().getDispatch(type);
            var season = world.getSeasonManager().getCurrentSeason();
            output.printf("%d %d %s %.9f %.1f %b %b\n", type.getMaxY(world) + 1, type.getOceanY(),
                season == null ? "-" : season.getId(), type.getCelestialAngle(world, 23500L, 0f),
                fx.getCloudHeight(world), type.hasCeiling(), type.hasFloor());
            return;
        }
        if (args[0].equals("seasons")) {
            for (long t : new long[] {0, 335999, 336000, 672000, 1008000, 1344000}) {
                world.setWorldTime(t);
                output.printf("%s %.9f%n", world.getSeasonManager().getCurrentSeason().getId(),
                    type.getCelestialAngle(world, t, 0.25f));
            }
            return;
        }
        if (args[0].equals("atmosphere")) {
            net.minecraft.client.render.colorizer.Colorizers.registerColorizers();
            var camera = new Camera();
            var mc = net.minecraft.client.Minecraft.getMinecraft();
            if (mc == null)
                mc = new net.minecraft.client.Minecraft(new java.io.File("."), null);
            mc.currentWorld = world;
            mc.activeCamera = camera;
            var manager = new net.minecraft.client.render.FogManager(mc);
            net.minecraft.client.option.GameSettings.RENDER_DISTANCE.value = Integer.parseInt(args[3]);
            var chunk = type.createChunkGenerator(world).generate(0, 0);
            loaded.put(new Pos(0, 0), chunk);
            // Match the underground probe geometry even in void and Skyblock presets.
            world.setBlockWithNotify(0, 3, 0, Blocks.STONE.id());
            var fx = WorldTypeFXDispatcher.getInstance().getDispatch(type);
            for (long time : new long[] {6000, 16000, 23500}) {
                world.setWorldTime(time);
                world.updateSkyBrightness();
                for (var weather : new net.minecraft.core.world.weather.Weather[] {Weathers.OVERWORLD_CLEAR,
                         Weathers.OVERWORLD_RAIN, Weathers.OVERWORLD_SNOW, Weathers.OVERWORLD_STORM,
                         Weathers.OVERWORLD_FOG, Weathers.OVERWORLD_HELL_CLEAR,
                         Weathers.OVERWORLD_WOODS_CLEAR, Weathers.OVERWORLD_WINTER_SNOW,
                         Weathers.OVERWORLD_RAIN_BLOOD}) {
                    world.getWeatherManager().overrideWeather(weather, 1000, 0.8f);
                    world.updateSkyBrightness();
                    camera.y = time == 16000 ? 3.5 : 220.5;
                    manager.updateBrightness();
                    var sky = world.getSkyColor(camera, 0f);
                    var fog = world.getFogColor(camera, 0f);
                    var distance = net.minecraft.client.option.GameSettings.RENDER_DISTANCE;
                    float blend = 1f - (float) Math.pow(1f / (distance.highest + 8 - distance.value), 0.25);
                    float[] fogColor = weather.modifyFogColor(fog.x() + (sky.x() - fog.x()) * blend,
                        fog.y() + (sky.y() - fog.y()) * blend, fog.z() + (sky.z() - fog.z()) * blend, 0.8f);
                    output.printf("%d %b %b %.9f %.9f %.9f %.9f %.9f %.9f %.9f %.9f %d %.9f%n",
                        world.dimension.id, fx.hasSky(), fx.hasClouds(), world.getCelestialAngle(0f),
                        world.getStarBrightness(0f), sky.x(), sky.y(), sky.z(), fogColor[0], fogColor[1],
                        fogColor[2], type.getSkyDarken(world, time, 0f), manager.fogBrightness);
                }
            }
            return;
        }
        if (args[0].equals("weather_columns")) {
            weatherColumns(args, world, loaded, output);
            return;
        }
        if (args[0].equals("weather")) {
            world.setWorldTime(0);
            world.rand.setSeed(Long.parseLong(args[2]));
            var wm = world.getWeatherManager();
            wm.overrideWeather(Weathers.OVERWORLD_STORM, 1, 0.8f);
            for (int i = 0; i < 1005; i++) {
                wm.tick();
                if (i == 0 || i == 250 || i == 501 || i == 1004)
                    output.printf("%d %d %d %.9f %.9f%n", wm.getCurrentWeather().getId(),
                        wm.getNextWeather() == null ? -1 : wm.getNextWeather().getId(),
                        wm.getWeatherDuration(), wm.getWeatherIntensity(), wm.getWeatherPower());
            }
            return;
        }
        if (args[0].equals("edges")) {
            for (int x = -1; x <= 1; x++)
                for (int z = -1; z <= 1; z++) loaded.put(new Pos(x, z), new Chunk(world, x, z));
            edges(world, output, spawned);
            return;
        }
        if (args[0].equals("gameplay")) {
            for (int x=-1;x<=1;x++) for (int z=-1;z<=1;z++)
                loaded.put(new Pos(x,z), new Chunk(world,x,z));
            gameplay(world,output);
            return;
        }
        var gen = type.createChunkGenerator(world);
        if (streamedDungeon) streamedGenerator[0] = gen;
        int cx = Integer.parseInt(args[3]), cz = Integer.parseInt(args[4]);
        boolean decorated = args[0].equals("decorated") || args[0].equals("dungeon");
        // Nether pillars read terrain up to three chunks away from the decorated one.
        int radius = args[0].equals("decorated") && args[1].startsWith("NETHER_") ? 3
            : decorated || args[0].equals("lightning") || args[0].equals("light") ? 2 : 0;
        if (streamedDungeon) world.rand.setSeed(Long.parseLong(args[2]));
        int first = streamedDungeon ? -2 : -radius, last = streamedDungeon ? 1 : radius;
        for (int dz = first; dz <= last; dz++) {
            for (int dx = first; dx <= last; dx++) {
                var pos = new Pos(cx + dx, cz + dz);
                if (!loaded.containsKey(pos)) loaded.put(pos, gen.generate(pos.x(), pos.z()));
                if (streamedDungeon) {
                    // For this row-major 4x4 arrival sequence, the last of each
                    // owner's eight neighbors is its southeast corner.
                    if (dx >= first + 2 && dz >= first + 2) {
                        var owner = loaded.get(new Pos(pos.x() - 1, pos.z() - 1));
                        owner.isTerrainPopulated = true;
                        gen.decorate(owner);
                    }
                }
            }
        }
        if (args[0].equals("light")) {
            var block = net.minecraft.core.enums.LightLayer.Block;
            var sky = net.minecraft.core.enums.LightLayer.Sky;
            int sea = type.getOceanY();
            int ox = cx * 16, oz = cz * 16;
            for (int x = cx - 1; x <= cx + 1; x++)
                for (int z = cz - 1; z <= cz + 1; z++)
                    world.scheduleLightingUpdate(
                        block, 16 * x, sea - 12, 16 * z, 16 * x + 15, sea + 12, 16 * z + 15);
            while (world.updatingLighting()) {
            }
            // Sample the first exposed lava source on the west seam and the air above it.
            int lz = 0;
            while (lz < 16
                && (world.getBlockId(ox, sea - 1, oz + lz) != Blocks.FLUID_LAVA_STILL.id()
                    || world.getBlockId(ox, sea, oz + lz) != 0))
                lz++;
            if (lz == 16)
                throw new AssertionError("fixture lacks a surface lava source");
            for (int x = ox - 1; x <= ox + 1; x++)
                for (int y = sea - 1; y <= sea + 5; y++) {
                    var p = new TilePos(x, y, oz + lz);
                    output.printf("NAT %d %d %d %d %d %d%n", x, y, p.z, world.getBlockId(x, y, p.z),
                        world.getSavedLightValue(sky, p), world.getSavedLightValue(block, p));
                }
            // A sealed tunnel straddling the east seam isolates each individual source.
            for (int x = 8; x <= 23; x++)
                for (int y = 49; y <= 51; y++)
                    for (int z = 7; z <= 9; z++)
                        world.setBlock(
                            ox + x, y, oz + z, (x > 8 && x < 23 && y == 50 && z == 8) ? 0 : Blocks.STONE.id());
            for (var source : new net.minecraft.core.block.Block<?>[] {
                     Blocks.FLUID_LAVA_STILL, Blocks.FIRE, Blocks.GLOWSTONE}) {
                world.setBlock(ox + 15, 50, oz + 8, source.id());
                world.scheduleLightingUpdate(block, ox + 8, 49, oz + 7, ox + 23, 51, oz + 9);
                while (world.updatingLighting()) {
                }
                output.print("LIGHT " + source.id());
                for (int x = 9; x < 23; x++) {
                    var p = new TilePos(ox + x, 50, oz + 8);
                    output.print(
                        " " + (16 * world.getSavedLightValue(sky, p) + world.getSavedLightValue(block, p)));
                }
                output.println();
            }
            return;
        }
        if (args[0].equals("lightning")) {
            world.getWeatherManager().overrideWeather(Weathers.OVERWORLD_STORM, 1000, 1f);
            for (int[] point : new int[][] {{4, 12, 5}, {-5, 12, -4}, {9, 12, 0}}) {
                world.setBlock(point[0], point[1], point[2], Blocks.BLOCK_IRON.id());
            }
            var random = new java.util.Random(12345L) {
                @Override
                public int nextInt(int bound) {
                    // Force the storm strike and suppress the preceding snow-cleanup roll.
                    if (bound == 4)
                        return 1;
                    return bound == 100000 ? 0 : super.nextInt(bound);
                }
            };
            Weathers.OVERWORLD_STORM.doEnvironmentUpdate(world, random, 0, 0);
            output.printf("%d %d %d%n", strike[0], strike[1], strike[2]);
            return;
        }
        if (args[0].equals("portal_partial")) {
            // PORTAL-03/04: relight a frame whose top row already holds portal
            // blocks, recolour it, then break one frame block.
            for (int w = 0; w < 4; w++)
                for (int h = 0; h < 5; h++)
                    if (w == 0 || w == 3 || h == 0 || h == 4)
                        world.setBlock(2, 20 + h, 2 + w, Blocks.OBSIDIAN.id());
            world.setBlockAndMetadata(2, 23, 3, Blocks.PORTAL_NETHER.id(), 1);
            world.setBlockAndMetadata(2, 23, 4, Blocks.PORTAL_NETHER.id(), 1);
            world.setBlockWithNotify(2, 21, 3, Blocks.FIRE.id());
            var logic = (net.minecraft.core.block.BlockLogicPortal) Blocks.PORTAL_NETHER.getLogic();
            for (int w = 1; w <= 2; w++)
                for (int h = 1; h <= 3; h++)
                    output.printf("%d %d%n", world.getBlockId(2, 20 + h, 2 + w),
                        world.getBlockMetadata(2, 20 + h, 2 + w));
            logic.setColor(world, new TilePos(2, 22, 4), net.minecraft.core.util.helper.DyeColor.RED);
            for (int w = 1; w <= 2; w++)
                for (int h = 1; h <= 3; h++)
                    output.printf("%d %d%n", world.getBlockId(2, 20 + h, 2 + w),
                        world.getBlockMetadata(2, 20 + h, 2 + w));
            world.setBlockWithNotify(2, 22, 2, 0);
            for (int w = 1; w <= 2; w++)
                for (int h = 1; h <= 3; h++)
                    output.printf("%d %d%n", world.getBlockId(2, 20 + h, 2 + w),
                        world.getBlockMetadata(2, 20 + h, 2 + w));
            return;
        }
        if (args[0].equals("portal")) {
            for (int axis = 0; axis < 2; axis++) {
                final int z0 = 2 + axis * 6;
                for (int w = 0; w < 4; w++)
                    for (int h = 0; h < 5; h++) {
                        int x = 2 + (axis == 0 ? w : 0), z = z0 + (axis == 1 ? w : 0);
                        if (w == 0 || w == 3 || h == 0 || h == 4)
                            world.setBlock(x, 20 + h, z, Blocks.OBSIDIAN.id());
                    }
                var origin = new TilePos(2 + (axis == 0 ? 1 : 0), 21, z0 + (axis == 1 ? 1 : 0));
                world.setBlock(origin.x, origin.y, origin.z, Blocks.FIRE.id());
                var logic = (net.minecraft.core.block.BlockLogicPortal) Blocks.PORTAL_NETHER.getLogic();
                if (world.getBlockId(origin.x, origin.y, origin.z) != Blocks.PORTAL_NETHER.id())
                    logic.tryToCreatePortal(world, origin, null);
                for (int w = 1; w <= 2; w++)
                    for (int h = 1; h <= 3; h++) {
                        int x = 2 + (axis == 0 ? w : 0), z = z0 + (axis == 1 ? w : 0);
                        output.printf("%d %d%n", world.getBlockId(x, 20 + h, z),
                            world.getBlockMetadata(x, 20 + h, z));
                    }
            }
            return;
        }
        if (decorated) {
            // Fluid and fire callbacks use the independent world tick RNG.
            world.rand.setSeed(Long.parseLong(args[2]));
            for (int dz = -1; dz <= 0; dz++)
                for (int dx = -1; dx <= 0; dx++) gen.decorate(loaded.get(new Pos(cx + dx, cz + dz)));
        }
        var chunk = loaded.get(new Pos(cx, cz));
        if (args[0].equals("dungeon") || streamedDungeon) {
            for (int y = 0; y < 256; y++)
                for (int z = 0; z < 16; z++)
                    for (int x = 0; x < 16; x++) {
                        int id = chunk.getBlockID(x, y, z);
                        if (id != Blocks.MOBSPAWNER.id() && id != Blocks.CHEST_PLANKS_OAK.id()
                            && id != Blocks.STATUE_PIGMAN_LOWER.id()
                            && id != Blocks.DISPENSER_COBBLE_STONE.id())
                            continue;
                        int wx = cx * 16 + x, wz = cz * 16 + z;
                        var tile = world.getTileEntity(wx, y, wz);
                        if (tile instanceof net.minecraft.core.block.entity.TileEntityMobSpawner spawner) {
                            output.printf(
                                "spawner %d %d %d %s %d%n", wx, y, wz, spawner.getMobId(), spawner.delay);
                        } else if (tile
                            instanceof net.minecraft.core.block.entity.TileEntityStatue statue) {
                            output.printf("statue %d %d %d %d%n", wx, y, wz, statue.getPose().ordinal());
                            for (int slot = 0; slot < statue.getNumArmorSlots(); slot++) {
                                var item = statue.getItemInArmorSlot(statue.getArmorSlotByIndex(slot));
                                if (item != null)
                                    output.printf("item %d %d %d %d%n", slot, item.itemID, item.stackSize,
                                        item.getMetadata());
                            }
                        } else if (tile
                            instanceof net.minecraft.core.player.inventory.container.Container chest) {
                            output.printf("%s %d %d %d%n",
                                id == Blocks.CHEST_PLANKS_OAK.id() ? "chest" : "dispenser", wx, y, wz);
                            for (int slot = 0; slot < chest.getContainerSize(); slot++) {
                                var item = chest.getItem(slot);
                                if (item != null)
                                    output.printf("item %d %d %d %d%n", slot, item.itemID, item.stackSize,
                                        item.getMetadata());
                            }
                        } else
                            throw new AssertionError("missing tile entity at " + wx + "," + y + "," + wz);
                    }
            return;
        }
        var data = ByteBuffer.allocate(196608).order(ByteOrder.LITTLE_ENDIAN);
        for (int y = 0; y < 256; y++)
            for (int z = 0; z < 16; z++)
                for (int x = 0; x < 16; x++) {
                    data.putShort((short) chunk.getBlockID(x, y, z));
                    data.put((byte) chunk.getBlockMetadata(x, y, z));
                }
        output.write(data.array());
    }

    // Query the installed client. Only the scenario and output format live in this project.
    /**
     * WEATHER-02, 03, 04, 08, 10 and 11: run one weather callback over a fixture of
     * exposed, roofed, frozen, flooded and lit columns. Arguments after the seed: weather
     * field, power, then "env", "load" or "tick".
     */
    static void weatherColumns(String[] args, WorldClient world, Map<Pos, Chunk> loaded,
                               java.io.PrintStream out) throws Exception {
        world.isClientSide = false;
        for (int x = -1; x <= 1; x++)
            for (int z = -1; z <= 1; z++) loaded.put(new Pos(x, z), new Chunk(world, x, z));
        var chunk = loaded.get(new Pos(0, 0));
        var biomes = new Biome[] {net.minecraft.core.world.biome.Biomes.OVERWORLD_PLAINS,
            net.minecraft.core.world.biome.Biomes.OVERWORLD_TAIGA,
            net.minecraft.core.world.biome.Biomes.OVERWORLD_DESERT,
            net.minecraft.core.world.biome.Biomes.OVERWORLD_GLACIER};
        for (int x = 0; x < 16; x++)
            for (int z = 0; z < 16; z++) {
                for (int y = 0; y < 16; y++)
                    chunk.setBlockBiome(
                        new net.minecraft.core.world.pos.ChunkTilePos(x, y, z), biomes[x / 4]);
                int k = Math.floorMod(x * 7 + z * 5, 12);
                boolean lit = x == 15 && z == 15;
                int top = k == 4 || k == 11 ? Blocks.ICE.id()
                    : k == 5                ? Blocks.FLUID_WATER_STILL.id()
                                            : Blocks.STONE.id();
                world.setBlockAndMetadata(x, 1, z, Blocks.STONE.id(), 0);
                world.setBlockAndMetadata(x, 2, z,
                    k == 5 || k == 11 ? Blocks.FLUID_WATER_STILL.id() : Blocks.STONE.id(), 0);
                world.setBlockAndMetadata(x, 3, z, lit ? Blocks.GLOWSTONE.id() : top, 0);
                int[] snow = {-1, 0, 3, 0x82, -1, -1, -1, 1, -1, -1, 6, -1};
                if (snow[k] >= 0)
                    world.setBlockAndMetadata(x, 4, z, Blocks.LAYER_SNOW.id(), snow[k]);
                if (k == 6)
                    world.setBlockAndMetadata(x, 10, z, Blocks.GLASS.id(), 0);
                if (k == 8)
                    world.setBlockAndMetadata(x, 4, z, Blocks.FENCE_PLANKS_OAK.id(), 0);
                if (k == 9)
                    world.setBlockAndMetadata(x, 7, z, Blocks.LEAVES_OAK.id(), 0);
            }
        while (world.updatingLighting()) {
        }
        var weather =
            (net.minecraft.core.world.weather.Weather) Weathers.class.getField(args[3]).get(null);
        world.getWeatherManager().overrideWeather(weather, 1000, Float.parseFloat(args[4]));
        var rand = new java.util.Random(Long.parseLong(args[2]));
        if (args[5].equals("load"))
            weather.doChunkLoadEffect(world, chunk);
        else if (args[5].equals("env"))
            for (int pass = 0; pass < 300; pass++)
                for (int x = 0; x < 16; x++)
                    for (int z = 0; z < 16; z++) weather.doEnvironmentUpdate(world, rand, x, z);
        else
            for (int x = 0; x < 16; x++)
                for (int z = 0; z < 16; z++)
                    if (world.getBlockId(x, 4, z) == Blocks.LAYER_SNOW.id())
                        Blocks.LAYER_SNOW.updateTick(world, new TilePos(x, 4, z), rand, true);
        for (int x = 0; x < 16; x++)
            for (int z = 0; z < 16; z++) {
                out.printf("%d %d:", x, z);
                for (int y = 1; y < 13; y++)
                    out.printf(" %d/%d", world.getBlockId(x, y, z), world.getBlockMetadata(x, y, z));
                out.println();
            }
        out.println(rand.nextInt());
    }

    static void lightmap(WorldClient w, java.io.PrintStream out) throws Exception {
        var mc = net.minecraft.client.Minecraft.getMinecraft();
        if (mc == null)
            mc = new net.minecraft.client.Minecraft(new java.io.File("."), null);
        mc.currentWorld = w;
        var helper = new net.minecraft.client.render.LightmapHelper(mc, null) {
            public void setLightmapTextureData(int[] pixels) {}
            public void enableLightmapRendering() {}
        };
        var data = helper.getClass().getSuperclass().getDeclaredField("lightmapData");
        data.setAccessible(true);
        net.minecraft.client.option.GameSettings.AMBIENT_OCCLUSION.value = true;
        helper.skyDarkenSmooth = 4.375f;
        for (float setting : new float[] {0, 0.5f, 1}) {
            net.minecraft.client.option.GameSettings.BRIGHTNESS.value = setting;
            for (boolean color : new boolean[] {false, true}) {
                for (int flash : new int[] {0, 1}) {
                    w.lightningFlicker = flash;
                    if (color)
                        helper.generateColorizedLightmap(w, 1);
                    else
                        helper.generateGrayLightmap(w, 1);
                    for (int pixel : (int[])data.get(helper)) {
                        out.write(pixel >> 16);
                        out.write(pixel >> 8);
                        out.write(pixel);
                    }
                }
            }
        }
    }

    static void tiles(java.io.PrintStream out) throws Exception {
        net.minecraft.core.block.entity.TileEntityDispatcher.init();
        int x = 0;
        for (String kind :
             "Basket Flag Activator Sensor Seat Timer FlowerJar JarButterfly MeshGold Noteblock".split(
                 " ")) {
            var entity = (net.minecraft.core.block.entity.TileEntity)Class
                             .forName("net.minecraft.core.block.entity.TileEntity" + kind)
                             .getConstructor()
                             .newInstance();
            var input = new com.mojang.nbt.tags.CompoundTag();
            var items = new com.mojang.nbt.tags.ListTag();
            var stack = new net.minecraft.core.item.ItemStack(16388, 3, 0)
                            .writeToNBT(new com.mojang.nbt.tags.CompoundTag());
            stack.putByte("Slot", (byte)1);
            if (kind.equals("Basket"))
                stack.putShort("Count", (short)123);
            items.addTag(stack);
            input.putList("Items", items);
            byte[] colors = new byte[96];
            java.util.Arrays.fill(colors, (byte)0xe4);
            input.putByteArray("Colors", colors);
            input.putByte("Selector", (byte)3);
            input.putShort("LockedSlots", (short)0x101);
            input.putInt("PlantedId", 310);
            input.putByte("PlantedData", (byte)2);
            input.putByte("color", (byte)2);
            input.putBoolean("hasItem", true);
            input.putCompound("item", stack);
            input.putByte("note", (byte)19);
            entity.readAdditionalData(input);
            entity.tilePos.set(x++, 80, 0);
            var result = new com.mojang.nbt.tags.CompoundTag();
            if (kind.equals("Noteblock")) {
                // This legacy class has no registered dispatcher ID in 8.0.1.
                entity.writeAdditionalData(result);
            } else
                entity.writeToNBT(result);
            com.mojang.nbt.NbtIo.write(result, new java.io.DataOutputStream(out));
        }
    }

    static void survival(WorldClient w, java.io.PrintStream out,
                         java.util.List<net.minecraft.core.entity.Entity> spawned, boolean lifecycle)
        throws Exception {
        var p = new net.minecraft.core.entity.player.Player(w) {
            public void animate4() {}
            public void sendMessage(boolean b, net.minecraft.core.net.command.TextFormatting.Base f,
                                    String s) {}
            public void sendMessageTranslated(boolean b, net.minecraft.core.net.command.TextFormatting.Base f,
                                              String s, String... args) {}
            void jumping(boolean b) { isJumping = b; }
            void crouching(boolean b) { sneaking = b; }
        };
        p.uuid = new java.util.UUID(0, 1);
        p.setGamemodeOnLogin(net.minecraft.core.player.gamemode.Gamemodes.SURVIVAL);
        w.isClientSide = false;
        if (lifecycle) {
            w.setDifficulty(0, false);
            w.players.add(p);
            w.setBlockAndMetadata(8, 80, 8, 610, 8);
            w.setBlockAndMetadata(8, 80, 7, 610, 0);
            p.setPos(8.5, 81, 7.5);
            for (long time : new long[] {6000, 18000}) {
                w.setWorldTime(time);
                w.updateSkyBrightness();
                var status = p.sleepInBedAt(8, 80, 8);
                out.printf("bed %d %s %b%n", time, status, p.isPlayerSleeping());
            }
            for (int i = 1; i <= 100; i++) {
                w.setWorldTime(18000 + i);
                p.tick();
                if (i == 1 || i == 99 || i == 100)
                    out.printf("sleep %d %d %b%n", i, p.getSleepTimer(), p.isPlayerFullyAsleep());
            }
            var morning = net.minecraft.core.world.World.class.getDeclaredMethod("updateSleepingPlayers");
            morning.setAccessible(true);
            morning.invoke(w);
            out.printf("morning %d%n", w.getWorldTime());
            var ball = new net.minecraft.core.entity.projectile.ProjectileCannonballBouncy(w, 8.5, 120., 8.5);
            ball.zd = 0.75;
            ball.xd = ball.yd = 0;
            ball.tick();
            out.printf("bounce %.9f %.9f%n", ball.yd, ball.zd);
            return;
        }
        for (int id : new int[] {50,  51,  80,  81,  90,  91,  110, 140, 154, 160, 171, 471, 472,
                                 491, 493, 570, 573, 682, 683, 710, 711, 713, 714, 850, 852}) {
            var brush = new net.minecraft.core.item.ItemStack(16538, 1, 0);
            net.minecraft.core.item.ItemPaintBrush.setColor(
                brush, net.minecraft.core.util.helper.DyeColor.colorFromItemMeta(2));
            var q = new TilePos(8, 80, 8);
            w.setBlockAndMetadata(8, 80, 8, id, 1);
            brush.getItem().onUseOnBlock(brush, w, p, q, net.minecraft.core.util.helper.Side.TOP, 0.5, 0.5);
            out.printf("paint %d %d %d %d%n", id, w.getBlockId(8, 80, 8), w.getBlockData(q),
                       brush.getMetadata());
        }
        w.setBlockAndMetadata(8, 80, 8, 0, 0);
        for (int id :
             new int[] {16388, 16410, 16425, 16447, 16448, 16450, 16477, 16478, 16485, 16515, 16550, 16551}) {
            var s = new net.minecraft.core.item.ItemStack(id, 1, 0);
            var f = (net.minecraft.core.item.ItemFood)s.getItem();
            out.printf("food %d %d %d %d%n", id, f.getHealAmount(s), f.getTicksPerHeal(s),
                       f.getItemStackLimit(s));
        }
        for (int id : new int[] {840, 841}) {
            var f = (net.minecraft.core.block.BlockLogicEdible)Blocks.getBlock(id).getLogic();
            out.printf("bites %d %d %d%n", id, f.maxBites, f.getHealAmount(w, 8, 80, 8));
        }
        for (int i = 0; i < 36; i++)
            p.inventory.setItem(i, new net.minecraft.core.item.ItemStack(16388, 1, i));
        p.setCurrentItem(3);
        for (int offset : new int[] {9, 18, 27, 0, 27, 18, 9, 0}) {
            p.setHotbarOffset(offset);
            p.inventory.changeCurrentSlot(0);
            out.printf("row %d %d %d%n", p.inventory.getHotbarOffset(), p.inventory.getCurrentSlot(),
                       p.inventory.getCurrentItem().getMetadata());
        }
        p.setNoclip(true);
        for (float v : new float[] {0, 0.5f, 2, 5})
            for (float s : new float[] {0, 0.5f, 1}) {
                p.setPos(8.5, 80, 8.5);
                p.xd = p.yd = p.zd = 0;
                p.yRot = 0;
                p.setFlySpeed(v);
                p.setFlightSmoothness(s);
                p.jumping(true);
                p.moveEntityWithHeading(0, 0.98f);
                out.printf("fly %f %f %.10f %.10f%n", v, s, p.yd, p.zd);
            }
        p.setNoclip(false);
        for (int id : new int[] {70, 111}) {
            for (int y = 78; y <= 82; y++)
                w.setBlockAndMetadata(8, y, 8, id, 2);
            p.setPos(8.5, 80.5, 8.5);
            p.xd = 0;
            p.zd = 0;
            p.yd = -1;
            p.onGround = false;
            p.jumping(false);
            p.moveEntityWithHeading(0, 0);
            out.printf("climb %d %.10f ", id, p.yd);
            p.jumping(true);
            p.moveEntityWithHeading(0, 0);
            out.printf("%.10f%n", p.yd);
        }
        for (int y = 78; y <= 82; y++)
            w.setBlockAndMetadata(8, y, 8, 0, 0);
        var pos = new TilePos(8, 80, 8);
        p.setPos(8.5, 80.5, 8.5);
        p.fallDistance = 10;
        Blocks.COBWEB.getLogic().onEntityCollision(w, pos, p);
        double oldX = p.x, oldY = p.y;
        p.move(0.4, -0.5, 0.4);
        out.printf("web %.8f %.8f %.3f%n", p.x - oldX, p.y - oldY, p.fallDistance);
        for (boolean sneak : new boolean[] {false, true}) {
            p.crouching(sneak);
            w.setBlockAndMetadata(8, 80, 8, 550, 2);
            p.tickCount = 20;
            p.setHealthRaw(20);
            p.heartsFlashTime = 0;
            p.stuckInSpikes = false;
            p.yd = -0.5;
            Blocks.SPIKES.getLogic().onEntityCollision(w, pos, p);
            out.printf("spike %b %d %b %.3f%n", sneak, p.getHealth(), p.stuckInSpikes, p.yd);
        }
        for (int id : new int[] {16508, 16501}) {
            var quiver = new net.minecraft.core.item.ItemStack(id, 1, 0);
            var bow = new net.minecraft.core.item.ItemStack(16389, 1, 0);
            p.setItemInArmorSlot(net.minecraft.core.enums.HumanArmorShape.CHEST, quiver);
            spawned.clear();
            bow.getItem().onUse(bow, w, p);
            out.printf("quiver %d %d %s%n", id, quiver.getMetadata(),
                       spawned.get(0).getClass().getSimpleName());
        }
        var gun = new net.minecraft.core.item.ItemStack(16502, 1, 6);
        p.inventory.setItem(2, new net.minecraft.core.item.ItemStack(16505, 1, 0));
        gun = gun.getItem().onUse(gun, w, p);
        out.printf("load %d %d%n", gun.itemID, gun.getMetadata());
        spawned.clear();
        gun = gun.getItem().onUse(gun, w, p);
        out.printf("fire %d %d %s%n", gun.itemID, gun.getMetadata(),
                   spawned.get(0).getClass().getSimpleName());
    }

    static void gameplay(WorldClient world, java.io.PrintStream out) throws Exception {
        var p = new net.minecraft.core.entity.player.Player(world) {
            public void animate4() {}
            public void sendMessage(boolean b, net.minecraft.core.net.command.TextFormatting.Base f, String msg) {}
            public void sendMessageTranslated(
                boolean b, net.minecraft.core.net.command.TextFormatting.Base f, String msg, String... args) {}
        };
        p.setGamemodeOnLogin(net.minecraft.core.player.gamemode.Gamemodes.SURVIVAL);
        p.setPos(8.5, 65, 8.5);
        p.onGround = true;
        var where = new TilePos(8, 65, 8);
        for (var b : new net.minecraft.core.block.Block<?>[] {
                 Blocks.STONE, Blocks.LOG_OAK, Blocks.OBSIDIAN, Blocks.ORE_IRON_STONE, Blocks.DIRT}) {
            for (int id : new int[] {0, 16398, 16402, 16385, 16406, 16413, 16495, 16399, 16414, 16384, 16412}) {
                var item = id == 0 ? null : new net.minecraft.core.item.ItemStack(id, 1, 0);
                p.inventory.setItem(0, item);
                boolean silk = item != null && item.getItem().isSilkTouch() && p.canHarvestBlock(b);
                out.printf("M %d %d %s %s %s %s %s%n", b.id(), id, b.getHardness(), p.getCurrentPlayerStrVsBlock(b),
                    p.canHarvestBlock(b), silk,
                    b.getStrength(world, where, net.minecraft.core.util.helper.Side.TOP, p));
            }
        }
        for (var i : net.minecraft.core.item.Item.itemsList) {
            if (i != null) {
                var defaultStack = i.getDefaultStack();
                out.printf("FUEL %d %d %d%n", i.id,
                    net.minecraft.core.crafting.LookupFuelFurnace.instance.getFuelYield(defaultStack),
                    net.minecraft.core.crafting.LookupFuelFurnaceBlast.instance.getFuelYield(defaultStack));
            }
            if (i instanceof net.minecraft.core.item.ItemArmor<?> a)
                out.printf("A %d %s %d %s%n", i.id,
                    a.getArmorPieceProtectionPercentage()
                        * a.getArmorMaterial().getProtection(net.minecraft.core.util.helper.DamageType.COMBAT),
                    i.getMaxDamage(),
                    a.getArmorPieceProtectionPercentage()
                        * a.getArmorMaterial().getProtection(net.minecraft.core.util.helper.DamageType.BLAST));
        }
        net.minecraft.core.entity.EntityDispatcher.init();
        var strength = net.minecraft.core.entity.monster.MobMonster.class.getDeclaredField("attackStrength");
        strength.setAccessible(true);
        for (int id = 19; id <= 38; id++) {
            var mob =
                (net.minecraft.core.entity.Mob) net.minecraft.core.entity.EntityDispatcher.getInstance().createEntity(
                    id, world);
            if (mob instanceof net.minecraft.core.entity.animal.MobFireflyCluster f)
                f.setClusterSize(2);
            if (mob != null)
                out.printf("E %d %d %s %s %d%n", id, mob.getMaxHealth(), mob.bbWidth, mob.bbHeight,
                    mob instanceof net.minecraft.core.entity.monster.MobMonster ? strength.getInt(mob) : 0);
        }
        world.isClientSide = false;
        for (int x = -2; x <= 19; x++) world.setBlockAndMetadataRaw(x, 14, 0, Blocks.STONE.id(), 0);
        for (int x = 0; x < 17; x++) world.setBlockAndMetadataRaw(x, 15, 0, Blocks.WIRE_REDSTONE.id(), 0);
        world.setBlockAndMetadataRaw(-1, 15, 0, Blocks.LEVER_COBBLE_STONE.id(), 21);
        var update = net.minecraft.core.block.BlockLogicWireRedstone.class.getDeclaredMethod(
            "updatePowerStrength", net.minecraft.core.world.World.class, net.minecraft.core.world.pos.TilePosc.class);
        update.setAccessible(true);
        update.invoke(Blocks.WIRE_REDSTONE.getLogic(), world, new TilePos(0, 15, 0));
        out.print("WIRE");
        for (int x = 0; x < 17; x++) out.print(" " + (world.getBlockMetadata(x, 15, 0) & 15));
        out.println();
        var torch = new TilePos(-1, 16, 0);
        world.setBlockAndMetadataRaw(-1, 15, 0, Blocks.STONE.id(), 0);
        world.setBlockAndMetadataRaw(-2, 15, 0, Blocks.LEVER_COBBLE_STONE.id(), 18);
        world.setBlockAndMetadataRaw(-1, 16, 0, Blocks.TORCH_REDSTONE_ACTIVE.id(), 5);
        Blocks.TORCH_REDSTONE_ACTIVE.updateTick(world, torch, new java.util.Random(1), false);
        out.printf("TORCH %d %d%n", world.getBlockId(-1, 16, 0), Blocks.TORCH_REDSTONE_ACTIVE.tickDelay());
        for (int m = 0; m < 4; m++) {
            var rp = new TilePos(6, 20, 0);
            world.setBlockAndMetadataRaw(6, 20, 0, Blocks.REPEATER_IDLE.id(), m << 2);
            world.setBlockAndMetadataRaw(6, 19, 0, Blocks.STONE.id(), 0);
            world.setBlockAndMetadataRaw(6, 20, 1, Blocks.LEVER_COBBLE_STONE.id(), 21);
            Blocks.REPEATER_IDLE.onNeighborChanged(world, rp, Blocks.LEVER_COBBLE_STONE);
            out.printf("DELAY %d %d%n", m, scheduledDelay);
        }
        for (int n : new int[] {1, 12, 13, -1}) {
            for (int x = 1; x <= 14; x++)
                world.setBlockAndMetadataRaw(x, 18, 0, x <= n ? Blocks.STONE.id() : Blocks.AIR.id(), 0);
            if (n < 0)
                world.setBlockAndMetadataRaw(1, 18, 0, Blocks.OBSIDIAN.id(), 0);
            int info = Blocks.PISTON_BASE.getLogic().testPushLine(
                world, new TilePos(0, 18, 0), net.minecraft.core.util.helper.Direction.EAST);
            out.printf("PISTON %d %d%n", n, info);
        }
        world.isClientSide = true;
        for (var material : new net.minecraft.core.block.Block<?>[] {Blocks.STONE, Blocks.DIRT, Blocks.OBSIDIAN}) {
            for (int x = 3; x <= 13; x++)
                for (int y = 59; y <= 69; y++)
                    for (int z = 3; z <= 13; z++) world.setBlock(x, y, z, material.id());
            var blast = new net.minecraft.core.world.Explosion(world, null, 8.5, 64.5, 8.5, 4) {
                void sample() {
                    calculateBlocksToDestroy();
                }
            };
            world.rand.setSeed(9981);
            blast.sample();
            out.printf("X %d %s", material.id(), material.blastResistance);
            blast.destroyedBlockPositions.stream()
                .map(q -> q.x + "," + q.y + "," + q.z)
                .sorted()
                .forEach(q -> out.print(" " + q));
            out.println();
        }
        for (String file : new String[] {"furnace", "blast_furnace", "trommel"})
            net.minecraft.core.data.DataLoader.loadRecipesFromFile("/recipes/" + file + ".json");
        var recipes = net.minecraft.core.data.registry.Registries.RECIPES;
        for (var r : recipes.getAllFurnaceRecipes()) {
            var s = r.getInput().resolve().get(0).copy();
            var f = new net.minecraft.core.block.entity.TileEntityFurnace();
            f.setItem(0, s.copy());
            f.setItem(1, new net.minecraft.core.item.ItemStack(net.minecraft.core.item.Items.COAL));
            for (int i = 0; i < f.maxCookTime; i++) f.tick();
            out.printf("F %s - %s %s %d %d%n", stack(s), stack(r.getOutput()), stack(f.getItem(2)), f.maxCookTime,
                f.currentBurnTime);
        }
        for (var r : recipes.getAllBlastFurnaceRecipes()) {
            var a = r.getInput()[0].resolve().get(0).copy();
            var b = r.getInput().length > 1 && r.getInput()[1] != null ? r.getInput()[1].resolve().get(0).copy() : null;
            var f = new net.minecraft.core.block.entity.TileEntityFurnaceBlast();
            f.setItem(1, a.copy());
            f.setItem(0, b == null ? null : b.copy());
            f.setItem(2, new net.minecraft.core.item.ItemStack(net.minecraft.core.item.Items.NETHERCOAL));
            for (int i = 0; i < f.maxCookTime; i++) f.tick();
            out.printf("B %s %s %s %s %d %d%n", stack(a), stack(b), stack(r.getOutput()), stack(f.getItem(3)),
                f.maxCookTime, f.currentBurnTime);
        }
        for (var r : recipes.getAllTrommelRecipes()) {
            var input = r.getInput().resolve().get(0);
            out.print("T " + stack(input));
            for (var entry : r.getOutput().getEntriesWithWeights()) {
                var l = entry.getObject();
                out.printf(" %s:%s:%d:%d:%d:%d", stack(l.getDefinedItemStack()), entry.getWeight(),
                    l.isRandomYield() ? l.getMinYield() : l.getFixedYield(),
                    l.isRandomYield() ? l.getMaxYield() : l.getFixedYield(), l.isRandomMeta() ? l.getMinMeta() : -1,
                    l.isRandomMeta() ? l.getMaxMeta() : -1);
            }
            out.println();
            var random = new java.util.Random(42);
            out.print("R");
            for (int i = 0; i < 64; i++) out.print(" " + stack(r.getOutput().getRandom(random).getItemStack(random)));
            out.println();
        }
    }
    static void edges(WorldClient world, java.io.PrintStream out,
        java.util.List<net.minecraft.core.entity.Entity> spawned) throws Exception {
        world.isClientSide = false;
        var earned = new java.util.TreeSet<String>();
        var player = new net.minecraft.core.entity.player.Player(world) {
            public void animate4() {}
            public void sendMessage(
                boolean b, net.minecraft.core.net.command.TextFormatting.Base f, String msg) {}
            public void sendMessageTranslated(
                boolean b, net.minecraft.core.net.command.TextFormatting.Base f, String msg, String... args) {}
            public void addStat(net.minecraft.core.achievement.stat.Stat stat, int n) {
                if (stat instanceof net.minecraft.core.achievement.Achievement a)
                    earned.add(a.statId.toString());
            }
            void alert(net.minecraft.core.entity.Mob mob, boolean attacking) {
                alertWolves(mob, attacking);
            }
        };
        player.uuid = new java.util.UUID(0, 1);
        player.setGamemodeOnLogin(net.minecraft.core.player.gamemode.Gamemodes.SURVIVAL);
        player.setPos(4, 20, 4);
        if (world.dimension == Dimension.NETHER) {
            earned.clear();
            player.tick();
            out.println("ENTER " + String.join(" ", earned));
            return;
        }
        for (var achievement : net.minecraft.core.achievement.Achievements.achievementList)
            out.println("ACH " + achievement.statId);
        var pos = new TilePos(4, 20, 4);
        var east = net.minecraft.core.util.helper.Direction.EAST;
        for (int block : new int[] {1, 180, 260, 682, 660, 640}) {
            world.setBlockAndMetadataRaw(6, 20, 4, block, 0);
            out.printf(
                "PULL %d %d%n", block, Blocks.PISTON_BASE_STICKY.getLogic().testPullLine(world, pos, east));
            world.setBlockAndMetadataRaw(5, 20, 4, block, 0);
            world.setBlockAndMetadataRaw(6, 20, 4, 0, 0);
            out.printf(
                "PUSH %d %d%n", block, Blocks.PISTON_BASE_STICKY.getLogic().testPushLine(world, pos, east));
            world.setBlockAndMetadataRaw(5, 20, 4, 0, 0);
        }
        var note = (net.minecraft.core.block.BlockLogicNote) Blocks.NOTEBLOCK.getLogic();
        world.setBlockAndMetadataRaw(4, 20, 4, Blocks.NOTEBLOCK.id(), 128);
        out.print("NOTES");
        for (int i = 0; i < 26; i++) {
            note.changePitch(world, pos, 1);
            out.print(" " + world.getBlockData(pos));
        }
        out.println();
        for (int id : new int[] {0, 1, 250, 190, 280, 810, 434, 682, 730, 439, 436}) {
            out.printf("INST %d %d%n", id,
                net.minecraft.core.block.BlockLogicNote.Instrument.getInstrumentFromBlock(Blocks.blocksList[id])
                    .index());
        }
        world.setBlockAndMetadataRaw(4, 19, 4, Blocks.STONE.id(), 0);
        world.setBlockAndMetadataRaw(4, 20, 4, Blocks.TORCH_REDSTONE_ACTIVE.id(), 5);
        out.print("TOGGLES");
        for (int i = 0; i < 20; i++) {
            world.setWorldTime(i * 2);
            world.setBlockAndMetadataRaw(3, 19, 4, Blocks.LEVER_COBBLE_STONE.id(), (i % 2 == 0) ? 18 : 2);
            world.getBlockType(pos).updateTick(world, pos, new java.util.Random(1), false);
            out.print(" " + world.getBlockId(4, 20, 4));
        }
        out.println();
        world.setBlockAndMetadataRaw(4, 20, 4, Blocks.DISPENSER_COBBLE_STONE.id(), 5);
        var dispenser = new net.minecraft.core.block.entity.TileEntityDispenser();
        world.setTileEntity(4, 20, 4, dispenser);
        boolean bucketWater = true;
        for (int id : new int[] {16390, 16460, 16472, 16562, 16562, 1}) {
            var item = new net.minecraft.core.item.ItemStack(id, 1, 0);
            if (id == 16562) {
                var state = bucketWater ? net.minecraft.core.item.ItemBucket.STATE_WATER
                                        : net.minecraft.core.item.ItemBucket.STATE_LAVA;
                net.minecraft.core.item.ItemBucket.setState(item, state);
                net.minecraft.core.item.ItemBucket.setCharges(item, 1);
                bucketWater = !bucketWater;
            }
            dispenser.setItem(0, item);
            spawned.clear();
            Blocks.DISPENSER_COBBLE_STONE.updateTick(world, pos, new java.util.Random(0), false);
            var e = spawned.get(0);
            String state = e instanceof net.minecraft.core.entity.EntityItem drop && id == 16562
                ? net.minecraft.core.item.ItemBucket.getState(drop.item).toString()
                : "-";
            out.printf("DISP %d %s %s%n", id, e.getClass().getSimpleName(), state);
        }
        var wolf = new net.minecraft.core.entity.animal.MobWolf(world) {
            void decide() {
                updateAI();
            }
        };
        wolf.setPos(5, 20, 4);
        world.getChunkFromChunkCoords(0, 0).addEntity(wolf);
        player.setGamemodeOnLogin(net.minecraft.core.player.gamemode.Gamemodes.CREATIVE);
        player.inventory.setItem(
            0, new net.minecraft.core.item.ItemStack(net.minecraft.core.item.Items.BONE, 1));
        earned.clear();
        wolf.interact(player);
        out.printf("TAME %b %b %d %b %s%n", wolf.isWolfTamed(), wolf.isWolfSitting(), wolf.getHealth(),
            player.uuid.equals(wolf.getWolfOwner()), String.join(" ", earned));
        player.setGamemodeOnLogin(net.minecraft.core.player.gamemode.Gamemodes.SURVIVAL);
        for (var food : net.minecraft.core.item.Item.itemsList) {
            if (food instanceof net.minecraft.core.item.ItemFood f && f.getIsWolfsFavoriteMeat()) {
                wolf.setHealthRaw(1);
                player.inventory.setItem(0, new net.minecraft.core.item.ItemStack(food, 2));
                wolf.interact(player);
                out.printf("MEAT %d %d %d%n", food.id, wolf.getHealth(), player.inventory.getItem(0).stackSize);
            }
        }
        player.inventory.setItem(0, null);
        wolf.setWolfSitting(false);
        wolf.interact(player);
        out.printf("SIT %b ", wolf.isWolfSitting());
        wolf.interact(player);
        out.println(wolf.isWolfSitting());
        var enemy = new net.minecraft.core.entity.monster.MobZombie(world);
        for (boolean sitting : new boolean[] {false, true})
            for (boolean attacking : new boolean[] {false, true}) {
                wolf.setTarget(null);
                wolf.setWolfSitting(sitting);
                player.alert(enemy, attacking);
                boolean alerted = wolf.getTarget() == enemy;
                wolf.decide();
                out.printf("ASSIST %b %b %b %b%n", sitting, attacking, alerted, wolf.getTarget() == enemy);
            }
        world.players.add(player);
        for (int x = 0; x <= 15; x++)
            for (int z = 0; z <= 8; z++) world.setBlockAndMetadataRaw(x, 19, z, Blocks.STONE.id(), 0);
        for (boolean sitting : new boolean[] {false, true}) {
            var follower = new net.minecraft.core.entity.animal.MobWolf(world) {
                {
                    random.setSeed(0x5EEDL);
                }
            };
            follower.setWolfTamed(true);
            follower.setWolfOwner(player.uuid);
            follower.setWolfSitting(sitting);
            follower.setPos(12, 20, 4);
            follower.onGround = true;
            for (int i = 0; i < 20; i++) follower.tick();
            out.printf("FOLLOW %b %b%n", sitting, follower.x < 11.9);
        }
        for (int x = 0; x < 16; x++)
            for (int z = 0; z < 16; z++) world.setBlockAndMetadataRaw(x, 19, z, Blocks.GRASS.id(), 0);
        // Seeds 83 and 71 exercise the first and second idle draws after those two draws.
        for (int seed : new int[] {1, 83, 71})
            for (boolean sitting : new boolean[] {false, true}) {
                var roamer = new net.minecraft.core.entity.animal.MobWolf(world) {
                    boolean decide() {
                        random.setSeed(seed);
                        // The spawn draw for the dog disc, then Mob.baseTick's living-sound
                        // roll (AUDIO-08), precede the first AI step of a live wolf.
                        random.nextInt(25);
                        random.nextInt(1000);
                        updateAI();
                        return hasPath();
                    }
                };
                roamer.setPos(8.5, 20, 4.5);
                roamer.onGround = true;
                roamer.setWolfTamed(true);
                roamer.setWolfOwner(player.uuid);
                roamer.setWolfSitting(sitting);
                out.printf("ROAM %d %b %b%n", seed, sitting, roamer.decide());
            }
        var wild = new net.minecraft.core.entity.animal.MobWolf(world);
        wild.hurt(player, 1, net.minecraft.core.util.helper.DamageType.COMBAT);
        out.printf("ANGRY %b%n", wild.isWolfAngry());
        for (var mob :
            new net.minecraft.core.entity.Mob[] {enemy, new net.minecraft.core.entity.animal.MobCow(world),
                new net.minecraft.core.entity.monster.MobSlime(world)}) {
            earned.clear();
            player.killed(mob);
            out.println("KILL " + mob.getClass().getSimpleName() + " " + String.join(" ", earned));
        }
        for (int id : new int[] {280, 1072, 16462, 16392, 16393, 16498, 16488, 16555, 232, 233, 730}) {
            earned.clear();
            var drop = new net.minecraft.core.entity.EntityItem(
                world, 4, 20, 4, new net.minecraft.core.item.ItemStack(id, 1, 0));
            drop.playerTouch(player);
            out.println("PICKUP " + id + " " + String.join(" ", earned));
        }
        var grid = new net.minecraft.core.player.inventory.container.ContainerCrafting(null, 3, 3);
        var furnace =
            new net.minecraft.core.player.inventory.slot.SlotFurnace(player, player.inventory, 0, 0, 0);
        for (int id : new int[] {16393, 16425, 16478}) {
            earned.clear();
            furnace.onTake(new net.minecraft.core.item.ItemStack(id, 1, 0));
            out.println("SMELT " + id + " " + String.join(" ", earned));
        }
        var result = new net.minecraft.core.player.inventory.slot.SlotResult(player, grid, grid, 0, 0, 0);
        for (int id : new int[] {
                 650, 16398, 16402, 16385, 16406, 16413, 16495, 660, 16418, 16396, 16425, 16482, 662, 16498,
                 16535, 16502, 16430, 16433, 824, 16563}) {
            earned.clear();
            result.onTake(new net.minecraft.core.item.ItemStack(id, 1, 0));
            out.println("CRAFT " + id + " " + String.join(" ", earned));
        }
    }

    static String stack(net.minecraft.core.item.ItemStack s) {
        return s == null ? "-" : s.itemID + "," + s.stackSize + "," + s.getMetadata();
    }
}
