import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.client.Minecraft;
import net.minecraft.client.input.PlayerInput;
import net.minecraft.core.block.Blocks;
import net.minecraft.core.entity.player.Player;
import net.minecraft.core.enums.LightLayer;
import net.minecraft.core.item.ItemStack;
import net.minecraft.core.player.Session;
import net.minecraft.core.player.gamemode.Gamemodes;
import net.minecraft.core.util.phys.HitResult;
import org.lwjgl.glfw.GLFW;
import org.lwjgl.input.Keyboard;

/** Drives the installed single-player client's movement and interaction code one tick at a time. */
public final class BtaReplayOracle {
    static final Gson JSON = new GsonBuilder().serializeNulls().create();
    static final Method CLICK;
    static {
        try {
            CLICK = Minecraft.class.getDeclaredMethod("clickMouse", int.class, boolean.class, boolean.class);
            CLICK.setAccessible(true);
        } catch (ReflectiveOperationException e) { throw new ExceptionInInitializerError(e); }
    }

    static void move(Player player, JsonArray pos) {
        player.moveTo(pos.get(0).getAsDouble(), pos.get(1).getAsDouble(), pos.get(2).getAsDouble(),
                      player.yRot, player.xRot);
        player.xd = player.yd = player.zd = 0;
    }

    static void pressKey(Minecraft mc, String key) throws Exception {
        if (!key.matches("Digit[1-9]")) throw new IllegalArgumentException("unsupported key " + key);
        int glfwCode = GLFW.GLFW_KEY_0 + Integer.parseInt(key.substring("Digit".length()));
        long window = GLFW.glfwGetCurrentContext();
        var callback = GLFW.glfwSetKeyCallback(window, null);
        if (callback == null) throw new IllegalStateException("missing game keyboard callback");
        GLFW.glfwSetKeyCallback(window, callback);
        callback.invoke(window, glfwCode, 0, GLFW.GLFW_PRESS, 0);
        callback.invoke(window, glfwCode, 0, GLFW.GLFW_RELEASE, 0);
        Keyboard.poll();
        if (Keyboard.getNumKeyboardEvents() == 0)
            throw new IllegalStateException("missing Java keyboard event for " + key);
    }

    static void frame(Minecraft mc, JsonObject input) throws Exception {
        var p = mc.thePlayer;
        if (input.has("yaw")) p.yRot = input.get("yaw").getAsFloat();
        if (input.has("pitch")) p.xRot = input.get("pitch").getAsFloat();
        if (input.has("key_press")) pressKey(mc, input.get("key_press").getAsString());
        if (input.has("commands")) for (var element : input.getAsJsonArray("commands")) {
            var cmd = element.getAsJsonObject();
            if (cmd.has("teleport")) move(p, cmd.getAsJsonArray("teleport"));
            else if (cmd.has("set_time")) mc.currentWorld.setWorldTime(cmd.get("set_time").getAsLong());
            else if (cmd.has("pick_creative")) {
                var block = Blocks.getBlock(cmd.get("pick_creative").getAsInt());
                var stack = new ItemStack(block.asItem());
                stack.stackSize = stack.getMaxStackSize();
                p.inventory.setItem(p.inventory.getCurrentSlot(), stack);
            } else throw new IllegalArgumentException("unsupported command " + cmd);
        }
        p.input = new PlayerInput(mc) {
            @Override public void tick(Player player) {
                moveForward = input.has("forward") ? input.get("forward").getAsFloat() : 0;
            }
        };
        mc.worldRenderer.getMouseOver(1.0f);
        if (input.has("use_pressed") && input.get("use_pressed").getAsBoolean()) CLICK.invoke(mc, 1, true, false);
        if (input.has("attack_held") && input.get("attack_held").getAsBoolean()) CLICK.invoke(mc, 0, true, false);
        int before = p.tickCount;
        mc.runTick();
        // Observe settled light, independent of how many render frames fit between ticks.
        settleLight(mc);
        if (p.tickCount != before + 1) throw new IllegalStateException("Java player did not tick once: " + before + " -> " + p.tickCount);
    }

    static Map<String, Object> sample(Minecraft mc, int tick, String phase, int[][] watch) {
        var p = mc.thePlayer;
        mc.worldRenderer.getMouseOver(1.0f);
        var row = new LinkedHashMap<String, Object>();
        row.put("tick", tick);
        row.put("phase", phase);
        row.put("position", List.of(p.x, p.bb.minY, p.z));
        row.put("velocity", List.of(p.xd, p.yd, p.zd));
        row.put("grounded", p.onGround);
        row.put("slot", p.inventory.getCurrentSlot());
        var stack = p.inventory.getCurrentItem();
        row.put("stack", stack == null ? null : List.of(stack.itemID, stack.stackSize, stack.getMetadata()));
        row.put("target", mc.objectMouseOver instanceof HitResult.Tile t ?
            List.of(t.tilePos.x(), t.tilePos.y(), t.tilePos.z(), t.side.id) : null);
        var blocks = new ArrayList<>();
        var world = mc.currentWorld;
        for (int[] pos : watch) {
            int x = pos[0], y = pos[1], z = pos[2];
            blocks.add(List.of(world.getBlockId(x,y,z), world.getBlockMetadata(x,y,z),
                world.getSavedLightValue(LightLayer.Sky,x,y,z), world.getSavedLightValue(LightLayer.Block,x,y,z)));
        }
        row.put("blocks", blocks);
        return row;
    }

    // World reopens initialise the random-tick coordinate LCG and callback RNG
    // independently of the saved terrain seed. Pin both at the replay boundary.
    static void seedTicks(Minecraft mc, long seed) throws ReflectiveOperationException {
        var lcg = net.minecraft.core.world.World.class.getDeclaredField("updateLCG");
        lcg.setAccessible(true);
        lcg.setInt(mc.currentWorld, new java.util.Random(seed).nextInt());
        mc.currentWorld.rand.setSeed(seed);
    }

    static void loadNeighborhood(Minecraft mc) {
        int cx = (int) Math.floor(mc.thePlayer.x / 16.0);
        int cz = (int) Math.floor(mc.thePlayer.z / 16.0);
        for (int dx = -3; dx <= 3; dx++)
            for (int dz = -3; dz <= 3; dz++) mc.currentWorld.getChunkFromChunkCoords(cx + dx, cz + dz);
    }

    static void settleLight(Minecraft mc) {
        for (int i = 0; mc.currentWorld.updatingLighting(); i++)
            if (i >= 2000) throw new IllegalStateException("fixture lighting did not settle");
    }

    static void run(Path dir, JsonObject script, Path out) throws Exception {
        var window = new BtaVisualOracle.HiddenGameWindow(1280, 720);
        var mc = new Minecraft(dir.toFile(), window);
        mc.session = new Session("Player", "00000000-0000-0000-0000-000000000000", "-");
        mc.startGame();
        var shot = new BtaVisualOracle.Shot();
        shot.world_type = "flat";
        shot.create_seed = script.get("seed").getAsLong();
        shot.hud = true;
        var settings = new BtaVisualOracle.Manifest();
        settings.render_distance = 4;
        BtaVisualOracle.applySettings(mc, settings, shot);
        BtaVisualOracle.openWorld(mc, shot, null);
        mc.changeWorld(null);
        String worldName = "gen_" + shot.create_seed + "_flat";
        Path save = dir.resolve("saves").resolve(worldName);
        // Both engines reopen copies of this same closed, Java-generated world.
        try (var files = Files.walk(save)) {
            for (var file : files.toList()) Files.copy(file, dir.resolve("fixture").resolve(save.relativize(file)));
        }
        mc.startWorld(worldName);
        mc.displayScreen(null);
        mc.inGameHasFocus = true;
        mc.isGamePaused = false;
        var initial = script.getAsJsonObject("initial_player");
        var p = mc.thePlayer;
        p.setGamemode(Gamemodes.CREATIVE);
        p.yRot = initial.get("yaw").getAsFloat();
        p.xRot = initial.get("pitch").getAsFloat();
        move(p, initial.getAsJsonArray("pos"));
        p.onGround = false;
        loadNeighborhood(mc);
        settleLight(mc);
        seedTicks(mc, shot.create_seed);
        int[][] watch = JSON.fromJson(script.get("watch"), int[][].class);
        var rows = new ArrayList<>();
        int tick = 0;
        for (var action : script.getAsJsonArray("actions")) {
            var a = action.getAsJsonObject();
            String phase = a.get("phase").getAsString();
            if (phase.equals("tick")) {
                frame(mc, a.getAsJsonObject("input"));
                tick++;
            } else if (phase.equals("reopen")) {
                mc.changeWorld(null);
                mc.startWorld(worldName);
                mc.displayScreen(null);
                mc.isGamePaused = false;
                loadNeighborhood(mc);
                settleLight(mc);
                seedTicks(mc, shot.create_seed);
            } else if (phase.equals("screenshot")) {
                for (int i = 0; i < 4; i++) BtaVisualOracle.renderFrame(mc);
                BtaVisualOracle.saveFramebufferPng(1280, 720, out.resolve(a.get("name").getAsString() + ".png"));
                continue;
            }
            rows.add(sample(mc, tick, phase, watch));
        }
        Files.writeString(out.resolve("java.json"), JSON.toJson(Map.of("frames", rows)));
        mc.changeWorld(null);
        window.free();
    }

    public static void main(String[] args) {
        try {
            run(Path.of(args[0]), JsonParser.parseString(Files.readString(Path.of(args[1]))).getAsJsonObject(), Path.of(args[2]));
            System.exit(0);
        } catch (Throwable e) { e.printStackTrace(); System.exit(1); }
    }
}
