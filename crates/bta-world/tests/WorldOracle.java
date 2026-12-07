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
        var strike = new int[3];
        var world = new WorldClient(null, new LevelStorageDummy(), config, dimension) {
            @Override
            public boolean addWeatherEffect(net.minecraft.core.entity.Entity bolt) {
                strike[0] = (int) bolt.x;
                strike[1] = (int) bolt.y;
                strike[2] = (int) bolt.z;
                return true;
            }
            @Override
            public void scheduleBlockUpdate(net.minecraft.core.world.pos.TilePosc pos,net.minecraft.core.block.Block<?> b,long delay){
                if(args[0].equals("gameplay")) scheduledDelay=delay;
                else super.scheduleBlockUpdate(pos,b,delay);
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
                        return loaded.getOrDefault(new Pos(pos.x(), pos.z()), blankChunk);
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
        if (args[0].equals("gameplay")) {
            for (int x=-1;x<=1;x++) for (int z=-1;z<=1;z++)
                loaded.put(new Pos(x,z), new Chunk(world,x,z));
            gameplay(world,output);
            return;
        }
        var gen = type.createChunkGenerator(world);
        int cx = Integer.parseInt(args[3]), cz = Integer.parseInt(args[4]);
        boolean decorated = args[0].equals("decorated") || args[0].equals("dungeon");
        int radius = decorated || args[0].equals("lightning") ? 2 : 0;
        for (int dz = -radius; dz <= radius; dz++) {
            for (int dx = -radius; dx <= radius; dx++) {
                var pos = new Pos(cx + dx, cz + dz);
                loaded.put(pos, gen.generate(pos.x(), pos.z()));
            }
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
        if (args[0].equals("dungeon")) {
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
                boolean silk = item != null && item.getItem() instanceof net.minecraft.core.item.tool.ItemTool t
                    && t.isSilkTouch() && item.getStrVsBlock(b) > 1;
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
    static String stack(net.minecraft.core.item.ItemStack s) {
        return s == null ? "-" : s.itemID + "," + s.stackSize + "," + s.getMetadata();
    }
}
