

import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.ScreenCreateWorld;
import net.minecraft.client.gui.ScreenMainMenu;
import net.minecraft.client.gui.ScreenPause;
import net.minecraft.client.gui.ScreenPhotoMode;
import net.minecraft.client.gui.ScreenStats;
import net.minecraft.client.gui.achievements.ScreenAchievements;
import net.minecraft.client.gui.guidebook.ScreenGuidebook;
import net.minecraft.client.gui.options.ScreenOptions;
import net.minecraft.client.gui.options.data.OptionsPages;
import net.minecraft.client.gui.container.ScreenInventory;
import net.minecraft.client.gui.container.ScreenInventoryCreative;
import net.minecraft.client.option.GameSettings;
import net.minecraft.client.player.controller.PlayerControllerSP;
import net.minecraft.client.render.OpenGLHelper;
import net.minecraft.client.render.window.CursorShape;
import net.minecraft.client.render.window.GameWindowGLFW;
import net.minecraft.core.block.BlockLogicLeavesBase;
import net.minecraft.core.player.Session;
import net.minecraft.core.player.gamemode.Gamemodes;
import net.minecraft.core.util.debug.Debug;
import net.minecraft.core.world.settings.WorldConfiguration;
import net.minecraft.core.world.type.WorldTypeGroups;
import net.minecraft.core.world.type.WorldTypes;
import net.minecraft.core.world.weather.Weather;
import net.minecraft.core.world.weather.Weathers;
import org.lwjgl.BufferUtils;
import org.lwjgl.glfw.GLFW;
import org.lwjgl.opengl.GL;
import org.lwjgl.opengl.GL11;
import org.lwjgl.opengl.GL30;
import org.lwjgl.opengl.GLCapabilities;

import javax.imageio.ImageIO;
import java.awt.image.BufferedImage;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Offscreen GLFW/OpenGL visual reference oracle for Better than Adventure! 8.0.1.
 *
 * Launches a hidden (GLFW_VISIBLE=false) hardware OpenGL window so it never steals
 * focus, loads pinned worlds or the title screen, stabilizes chunk meshing at exact
 * camera poses, and writes PNG screenshots via glReadPixels for Java-vs-Rust Vulkan
 * visual parity comparison.
 */
public final class BtaVisualOracle {
    static final class Manifest {
        int width = 1280;
        int height = 720;
        int render_distance = 8;
        List<Shot> shots = new ArrayList<>();
    }

    static final class Shot {
        String name;
        String kind = "world"; // "title" | "screen" | "world"
        String save;           // save folder name inside <game-dir>/saves/
        Long create_seed;      // optional: create a fresh world with this seed
        String world_type;     // optional: "overworld" | "flat" | "extended" | "retro" | "winter" | "hell" | "woods" | "floating" | "paradise" | "inland" | "amplified" | "islands" | "beta_173" | "empty" | "debug"
        Integer dimension;     // optional: 0 (overworld), 1 (nether)
        String weather;        // optional: "clear" | "rain" | "snow" | "storm" | "blood-rain" | "fog"
        String screen;
        double[] camera;       // [eyeX, eyeY, eyeZ, yaw, pitch]
        Long time;             // optional world time override
        boolean hud = false;   // true = normal HUD+hand (immersiveMode=0), false = world only (immersiveMode=2)
        boolean f3;            // F3 debug overlay
        boolean smooth_lighting = true;
        Float fov;             // vertical world FOV in degrees
        Float brightness;
        Float gamma;
        Integer gui_scale;
        int max_settle_frames = 80;
        String out;            // absolute output PNG path
    }

    static final class HiddenGameWindow extends GameWindowGLFW {
        private final int width;
        private final int height;
        private CursorShape cursor = CursorShape.ARROW;

        HiddenGameWindow(int width, int height) {
            this.width = width;
            this.height = height;
        }

        @Override
        public void init(Minecraft mc, int ignoredW, int ignoredH) {
            this.mc = mc;
            if (!GLFW.glfwInit()) {
                throw new RuntimeException("GLFW initialization failed");
            }
            GLFW.glfwDefaultWindowHints();
            GLFW.glfwWindowHint(GLFW.GLFW_RESIZABLE, GLFW.GLFW_FALSE);
            GLFW.glfwWindowHint(GLFW.GLFW_VISIBLE, GLFW.GLFW_FALSE);
            GLFW.glfwWindowHint(GLFW.GLFW_FOCUSED, GLFW.GLFW_FALSE);
            GLFW.glfwWindowHint(GLFW.GLFW_DECORATED, GLFW.GLFW_FALSE);
            GLFW.glfwWindowHint(GLFW.GLFW_FOCUS_ON_SHOW, GLFW.GLFW_FALSE);
            GLFW.glfwWindowHint(GLFW.GLFW_OPENGL_FORWARD_COMPAT, GLFW.GLFW_FALSE);
            GLFW.glfwWindowHint(GLFW.GLFW_OPENGL_PROFILE, GLFW.GLFW_OPENGL_COMPAT_PROFILE);

            int[] pairs = OpenGLHelper.versionPairs;
            for (int i = 0; i < pairs.length; i += 2) {
                GLFW.glfwWindowHint(GLFW.GLFW_CONTEXT_VERSION_MAJOR, pairs[i]);
                GLFW.glfwWindowHint(GLFW.GLFW_CONTEXT_VERSION_MINOR, pairs[i + 1]);
                this.window = GLFW.glfwCreateWindow(width, height, "BTA Visual Oracle", 0L, 0L);
                if (this.window != 0L) {
                    break;
                }
            }
            if (this.window == 0L) {
                GLFW.glfwDefaultWindowHints();
                GLFW.glfwWindowHint(GLFW.GLFW_VISIBLE, GLFW.GLFW_FALSE);
                GLFW.glfwWindowHint(GLFW.GLFW_FOCUSED, GLFW.GLFW_FALSE);
                this.window = GLFW.glfwCreateWindow(width, height, "BTA Visual Oracle", 0L, 0L);
            }
            if (this.window == 0L) {
                throw new RuntimeException("Failed to create hidden GLFW OpenGL window");
            }
            GLFW.glfwMakeContextCurrent(this.window);
            GLFW.glfwSwapInterval(0);
            GLCapabilities caps = GL.createCapabilities(true);
            OpenGLHelper.testCapabilities(caps);
            org.lwjgl.opengl.Display.setWindow(this);
            try {
                Class<?> inputImpl = Class.forName("com.github.zarzelcow.legacylwjgl3.implementation.input.InputImplementation");
                Object kb = Class.forName("com.github.zarzelcow.legacylwjgl3.implementation.glfw.GLFWKeyboardImplementation").getDeclaredConstructor().newInstance();
                Object ms = Class.forName("com.github.zarzelcow.legacylwjgl3.implementation.glfw.GLFWMouseImplementation").getDeclaredConstructor().newInstance();
                Class<?> kbIf = Class.forName("com.github.zarzelcow.legacylwjgl3.implementation.input.KeyboardImplementation");
                Class<?> msIf = Class.forName("com.github.zarzelcow.legacylwjgl3.implementation.input.MouseImplementation");
                Object combined = Class.forName("com.github.zarzelcow.legacylwjgl3.implementation.input.CombinedInputImplementation")
                        .getDeclaredConstructor(kbIf, msIf).newInstance(kb, ms);
                java.lang.reflect.Method mk = org.lwjgl.input.Keyboard.class.getDeclaredMethod("create", inputImpl);
                mk.setAccessible(true);
                mk.invoke(null, combined);
                java.lang.reflect.Method mm = org.lwjgl.input.Mouse.class.getDeclaredMethod("create", inputImpl);
                mm.setAccessible(true);
                mm.invoke(null, combined);
            } catch (Exception e) {
                throw new RuntimeException("Failed to initialize legacy-lwjgl3 input", e);
            }
        }

        @Override public void toggleFullscreen() {}
        @Override public void updateWindowState() {}
        @Override public int getFrequency() { return 60; }
        @Override public void update() {
            if (window != 0L) {
                GLFW.glfwSwapBuffers(window);
                GLFW.glfwPollEvents();
            }
        }
        @Override public boolean shouldClose() { return false; }
        @Override public int getWidthScreenCoords() { return width; }
        @Override public int getHeightScreenCoords() { return height; }
        @Override public int getWidthPixels() { return width; }
        @Override public int getHeightPixels() { return height; }
        @Override public boolean isFocused() { return true; }
        @Override public boolean wasResized() { return false; }
        @Override public void setVsync(boolean vsync) {}
        @Override public void setCursorShape(CursorShape shape) { this.cursor = shape; }
        @Override public void setWindowSize(int w, int h) {}
        @Override public CursorShape getCursorShape() { return cursor; }
        @Override public long getHandle() { return window; }
        @Override public void free() {
            if (window != 0L) {
                GLFW.glfwDestroyWindow(window);
                window = 0L;
            }
            GLFW.glfwTerminate();
        }
    }

    static void renderFrame(Minecraft mc) {
        Debug.push("root");
        try {
            mc.renderer.beginRenderGame(1.0f);
            // Minecraft runs PlayerController.render before drawing the world.
            mc.ppm.render(1.0f);
            mc.worldRenderer.updateCameraAndRender(1.0f);
            mc.renderer.endRenderGame(1.0f);
        } finally {
            Debug.pop();
        }
    }

    static void saveFramebufferPng(int width, int height, Path outPath) throws Exception {
        GL11.glFinish();
        GL30.glBindFramebuffer(GL30.GL_READ_FRAMEBUFFER, 0);
        GL11.glReadBuffer(GL11.GL_BACK);
        GL11.glPixelStorei(GL11.GL_PACK_ALIGNMENT, 1);

        ByteBuffer buf = BufferUtils.createByteBuffer(width * height * 4);
        GL11.glReadPixels(0, 0, width, height, GL11.GL_RGBA, GL11.GL_UNSIGNED_BYTE, buf);

        BufferedImage img = new BufferedImage(width, height, BufferedImage.TYPE_INT_ARGB);
        int[] row = new int[width];
        for (int y = 0; y < height; y++) {
            int srcY = height - 1 - y;
            int base = srcY * width * 4;
            for (int x = 0; x < width; x++) {
                int r = buf.get(base + x * 4) & 0xFF;
                int g = buf.get(base + x * 4 + 1) & 0xFF;
                int b = buf.get(base + x * 4 + 2) & 0xFF;
                row[x] = (0xFF << 24) | (r << 16) | (g << 8) | b;
            }
            img.setRGB(0, y, width, 1, row, 0, width);
        }
        Files.createDirectories(outPath.toAbsolutePath().getParent());
        ImageIO.write(img, "PNG", outPath.toFile());
    }

    private static void pinCamera(Minecraft mc, double[] cam) {
        if (cam == null || cam.length < 5 || mc.thePlayer == null) {
            return;
        }
        double eyeX = cam[0];
        double eyeY = cam[1];
        double eyeZ = cam[2];
        float yaw = (float) cam[3];
        float pitch = (float) cam[4];

        mc.thePlayer.setGamemode(Gamemodes.CREATIVE);
        mc.thePlayer.setNoPhysics(true);
        mc.thePlayer.setNoclip(true);
        double feetY = eyeY - mc.thePlayer.getHeadHeight();
        mc.thePlayer.absMoveTo(eyeX, feetY, eyeZ, yaw, pitch);
        mc.thePlayer.xo = eyeX;
        mc.thePlayer.yo = feetY;
        mc.thePlayer.zo = eyeZ;
        mc.thePlayer.yRotO = yaw;
        mc.thePlayer.xRotO = pitch;
        mc.thePlayer.xd = 0.0;
        mc.thePlayer.yd = 0.0;
        mc.thePlayer.zd = 0.0;
        mc.thePlayer.onGround = false;
    }

    static void applySettings(Minecraft mc, Manifest manifest, Shot shot) {
        GameSettings.RENDER_DISTANCE.set(manifest.render_distance);
        GameSettings.VIEW_BOBBING.set(false);
        GameSettings.AMBIENT_OCCLUSION.set(shot.smooth_lighting);
        // Minecraft.run synchronizes this before rendering. The oracle drives render calls itself.
        BlockLogicLeavesBase.enableTreeShadowing = GameSettings.TREE_SHADOWS.value;
        GameSettings.THIRD_PERSON_VIEW.set(0);
        GameSettings.IMMERSIVE_MODE.set(shot.hud || shot.f3 ? 0 : 2);
        GameSettings.SHOW_DEBUG_SCREEN.set(shot.f3);
        GameSettings.CHUNK_REBUILDS_PER_FRAME.set(GameSettings.CHUNK_REBUILDS_PER_FRAME.highest);
        GameSettings.BRIGHTNESS.set(shot.brightness == null ? GameSettings.BRIGHTNESS.getDefaultValue() : shot.brightness);
        GameSettings.GAMMA.set(shot.gamma == null ? GameSettings.GAMMA.getDefaultValue() : shot.gamma);
        GameSettings.GUI_SCALE.set(shot.gui_scale == null ? GameSettings.GUI_SCALE.getDefaultValue() : shot.gui_scale);
        mc.resolution.setScale(GameSettings.GUI_SCALE.value);
        if (shot.fov != null) {
            // WorldRenderer.getFOVModifier: fov = (int)(camera.getFov() * 100.0 + 30.0).
            float norm = Math.max(0.0f, Math.min(1.0f, (shot.fov - 30.0f) / 100.0f));
            // A float such as 0.08 rounds down. Java then truncates 37.9999998
            // to 37 degrees while the Rust camera renders the requested 38.
            if ((int) (norm * 100.0 + 30.0) < shot.fov.intValue() && norm < 1.0f) {
                norm = Math.nextUp(norm);
            }
            GameSettings.FOV.set(norm);
        } else {
            // Exact BTA 8.0.1 default GameSettings.FOV (0.40140846f -> 70 degrees).
            GameSettings.FOV.set(0.40140846f);
        }
    }

    private static void openScreen(Minecraft mc, String screen) {
        mc.displayScreen(switch (screen) {
            case "pause" -> new ScreenPause();
            case "inventory" -> new ScreenInventory(mc.thePlayer);
            case "creative" -> new ScreenInventoryCreative(mc.thePlayer);
            case "options_general" -> new ScreenOptions(null, OptionsPages.GENERAL);
            case "options_video" -> new ScreenOptions(null, OptionsPages.VIDEO);
            case "options_controls" -> new ScreenOptions(null, OptionsPages.CONTROLS);
            case "guidebook" -> new ScreenGuidebook(null);
            case "photo_mode" -> new ScreenPhotoMode();
            case "create_world" -> new ScreenCreateWorld(null);
            case "achievements" -> new ScreenAchievements(null, mc.statsCounter);
            case "stats" -> new ScreenStats(null, mc.statsCounter);
            default -> throw new IllegalArgumentException("Unknown screen " + screen);
        });
    }

    static void openWorld(Minecraft mc, Shot shot, String loadedWorldKey) {
        if (mc.playerController == null) {
            mc.playerController = new PlayerControllerSP(mc);
        }
        if (shot.save != null && !shot.save.isEmpty()) {
            if (!shot.save.equals(loadedWorldKey)) {
                mc.startWorld(shot.save);
            }
            return;
        }
        if (shot.create_seed != null) {
            String name = "gen_" + shot.create_seed + "_" + (shot.world_type != null ? shot.world_type : "overworld");
            if (!name.equals(loadedWorldKey)) {
                WorldConfiguration cfg = new WorldConfiguration();
                cfg.setWorldName(name);
                cfg.setNumericSeed(shot.create_seed);
                cfg.setGamemode(Gamemodes.CREATIVE);
                cfg.setCheatsEnabled(true);
                String wt = shot.world_type != null ? shot.world_type.toLowerCase() : "overworld";
                if (wt.startsWith("overworld.")) {
                    wt = wt.substring("overworld.".length());
                }
                var worldType = switch (wt) {
                    case "flat" -> WorldTypes.FLAT;
                    case "extended" -> WorldTypes.OVERWORLD_EXTENDED;
                    case "retro" -> WorldTypes.OVERWORLD_RETRO;
                    case "winter" -> WorldTypes.OVERWORLD_WINTER;
                    case "hell" -> WorldTypes.OVERWORLD_HELL;
                    case "woods" -> WorldTypes.OVERWORLD_WOODS;
                    case "floating" -> WorldTypes.OVERWORLD_FLOATING;
                    case "paradise" -> WorldTypes.OVERWORLD_PARADISE;
                    case "inland" -> WorldTypes.OVERWORLD_INLAND;
                    case "amplified" -> WorldTypes.OVERWORLD_AMPLIFIED;
                    case "islands" -> WorldTypes.OVERWORLD_ISLANDS;
                    case "beta_173", "b173" -> WorldTypes.OVERWORLD_BETA_173;
                    case "empty" -> WorldTypes.EMPTY;
                    case "debug" -> WorldTypes.DEBUG;
                    default -> WorldTypes.OVERWORLD_DEFAULT;
                };
                cfg.setWorldTypeGroup(new WorldTypeGroups.Group(worldType));
                mc.createAndStartWorld(cfg);
            }
        }
    }

    public static void main(String[] args) {
        try {
            runMain(args);
            System.exit(0);
        } catch (Throwable t) {
            t.printStackTrace(System.err);
            System.exit(1);
        }
    }

    private static void runMain(String[] args) throws Exception {
        Path gameDir = null;
        Path manifestPath = null;
        Path reportPath = null;
        for (int i = 0; i < args.length; i++) {
            if ("--game-dir".equals(args[i]) && i + 1 < args.length) {
                gameDir = Path.of(args[++i]);
            } else if ("--manifest".equals(args[i]) && i + 1 < args.length) {
                manifestPath = Path.of(args[++i]);
            } else if ("--report".equals(args[i]) && i + 1 < args.length) {
                reportPath = Path.of(args[++i]);
            }
        }
        if (gameDir == null || manifestPath == null) {
            System.err.println("Usage: BtaVisualOracle --game-dir <dir> --manifest <shots.json> [--report <report.json>]");
            System.exit(2);
        }

        Gson gson = new GsonBuilder().setPrettyPrinting().create();
        Manifest manifest = gson.fromJson(Files.readString(manifestPath, StandardCharsets.UTF_8), Manifest.class);

        HiddenGameWindow window = new HiddenGameWindow(manifest.width, manifest.height);
        Minecraft mc = new Minecraft(gameDir.toFile(), window);
        mc.session = new Session("Player", "00000000-0000-0000-0000-000000000000", "-");
        mc.startGame();

        String glRenderer = GL11.glGetString(GL11.GL_RENDERER);
        String glVersion = GL11.glGetString(GL11.GL_VERSION);

        Map<String, Object> report = new LinkedHashMap<>();
        report.put("gl_renderer", glRenderer);
        report.put("gl_version", glVersion);
        report.put("width", manifest.width);
        report.put("height", manifest.height);
        report.put("render_distance", manifest.render_distance);
        List<Map<String, Object>> results = new ArrayList<>();

        String currentWorldKey = null;
        try {
            for (Shot shot : manifest.shots) {
                long t0 = System.nanoTime();
                applySettings(mc, manifest, shot);
                Map<String, Object> entry = new LinkedHashMap<>();
                entry.put("name", shot.name);
                entry.put("kind", shot.kind);
                entry.put("out", shot.out);

                if ("title".equalsIgnoreCase(shot.kind) || "screen".equalsIgnoreCase(shot.kind)) {
                    if (mc.currentWorld != null) {
                        mc.changeWorld(null);
                        currentWorldKey = null;
                    }
                    mc.inGameHasFocus = false;
                    if ("title".equalsIgnoreCase(shot.kind)) {
                        mc.displayScreen(new ScreenMainMenu());
                    } else {
                        openScreen(mc, shot.screen);
                    }
                    for (int i = 0; i < 4; i++) {
                        renderFrame(mc);
                        window.update();
                    }
                    renderFrame(mc);
                    saveFramebufferPng(manifest.width, manifest.height, Path.of(shot.out));
                } else {
                    String targetKey = shot.save != null ? shot.save : ("gen_" + shot.create_seed + "_" + (shot.world_type != null ? shot.world_type : "overworld"));
                    openWorld(mc, shot, currentWorldKey);
                    currentWorldKey = targetKey;
                    if (shot.dimension != null && mc.currentWorld != null && mc.currentWorld.dimension.id != shot.dimension) {
                        mc.usePortal(shot.dimension, null);
                    }
                    mc.displayScreen(null);
                    mc.inGameHasFocus = true;
                    mc.isGamePaused = false;

                    pinCamera(mc, shot.camera);
                    if (shot.time != null && mc.currentWorld != null) {
                        mc.currentWorld.setWorldTime(shot.time);
                        mc.currentWorld.updateSkyBrightness();
                        mc.currentWorld.updateSeasonAndLight();
                        net.minecraft.client.render.colorizer.Colorizers.update(true);
                    }
                    if (shot.weather != null && mc.currentWorld != null && mc.currentWorld.getWeatherManager() != null) {
                        Weather w = switch (shot.weather.toLowerCase()) {
                            case "rain" -> Weathers.OVERWORLD_RAIN;
                            case "snow" -> Weathers.OVERWORLD_SNOW;
                            case "storm" -> Weathers.OVERWORLD_STORM;
                            case "blood-rain" -> Weathers.OVERWORLD_RAIN_BLOOD;
                            case "fog" -> Weathers.OVERWORLD_FOG;
                            default -> Weathers.OVERWORLD_CLEAR;
                        };
                        mc.currentWorld.getWeatherManager().overrideWeather(w, 24000L, 1.0f);
                    }

                    // Preload every chunk in render distance around the pinned camera.
                    if (mc.currentWorld != null && shot.camera != null && shot.camera.length >= 3) {
                        int camCx = (int) Math.floor(shot.camera[0] / 16.0);
                        int camCz = (int) Math.floor(shot.camera[2] / 16.0);
                        int r = Math.max(4, manifest.render_distance + 1);
                        for (int dx = -r; dx <= r; dx++) {
                            for (int dz = -r; dz <= r; dz++) {
                                mc.currentWorld.getChunkFromChunkCoords(camCx + dx, camCz + dz);
                            }
                        }
                    }
                    if (mc.currentWorld != null) {
                        // Drain pending sky/block light spread so tree canopies and caves are settled.
                        for (int k = 0; k < 2000 && mc.currentWorld.updatingLighting(); k++) {
                        }
                    }
                    if (mc.renderGlobal != null) {
                        mc.renderGlobal.allChanged();
                    }

                    // Converge renderer state (FogManager.fogBrightness steps 10% per tick -> 0.9^60 < 0.002)
                    // and tick dynamic textures (DynamicTextureWaterStill/Flow, lava, etc.) as in Minecraft.runTick().
                    for (int t = 0; t < 60; t++) {
                        pinCamera(mc, shot.camera);
                        if (shot.time != null && mc.currentWorld != null) {
                            mc.currentWorld.setWorldTime(shot.time);
                            mc.currentWorld.updateSkyBrightness();
                        }
                        // PlayerController ticks post-processing in the live client.
                        mc.ppm.tick();
                        mc.worldRenderer.updateRenderer();
                        if (mc.textureManager != null) {
                            mc.textureManager.updateDynamicTextures(false);
                        }
                    }

                    // Match Sim.settle_fog_brightness (100 ticks) and converge the slower
                    // 5% color adjustment without advancing animated textures.
                    for (int t = 60; t < 300; t++) {
                        if (t < 100) mc.worldRenderer.fogManager.updateBrightness();
                        mc.ppm.tick();
                    }

                    // Render frames until RenderGlobal.updateDirtyChunks returns true (dirtyChunks.isEmpty()).
                    int settleFrames = Math.max(40, shot.max_settle_frames);
                    int stable = 0;
                    for (int f = 0; f < settleFrames; f++) {
                        pinCamera(mc, shot.camera);
                        if (shot.time != null && mc.currentWorld != null) {
                            mc.currentWorld.setWorldTime(shot.time);
                        }
                        renderFrame(mc);
                        boolean allClean = true;
                        if (mc.renderGlobal != null && mc.activeCamera != null) {
                            for (int u = 0; u < 32; u++) {
                                allClean = mc.renderGlobal.updateDirtyChunks(mc.activeCamera);
                                if (allClean) {
                                    break;
                                }
                            }
                        }
                        window.update();
                        if (allClean) {
                            stable++;
                            if (stable >= 2) {
                                break;
                            }
                        } else {
                            stable = 0;
                        }
                    }

                    // Final clean frame readback before swap.
                    pinCamera(mc, shot.camera);
                    if (shot.time != null && mc.currentWorld != null) {
                        mc.currentWorld.setWorldTime(shot.time);
                        mc.currentWorld.updateSkyBrightness();
                        mc.currentWorld.updateSeasonAndLight();
                        net.minecraft.client.render.colorizer.Colorizers.update(true);
                    }
                    // ScreenInventory awards Taking Inventory. Keep one capture's
                    // unlocks and timed notifications out of subsequent captures.
                    mc.guiToasts = new net.minecraft.client.gui.toasts.GuiElementToastsHud(mc);
                    if ("achievements".equals(shot.screen)) {
                        for (var achievement : net.minecraft.core.achievement.Achievements.achievementList) {
                            mc.statsCounter.remove(achievement);
                        }
                    }
                    if (shot.screen != null && !shot.screen.isEmpty()) {
                        openScreen(mc, shot.screen);
                    }
                    // Settle HudIngame.prevVignetteBrightness to steady state so every shot
                    // renders real lighting regardless of shot order in the manifest.
                    if (mc.hudIngame != null && mc.thePlayer != null) {
                        try {
                            var vf = net.minecraft.client.gui.hud.HudIngame.class
                                    .getDeclaredField("prevVignetteBrightness");
                            vf.setAccessible(true);
                            float b = mc.thePlayer.getBrightness(1.0f);
                            vf.setFloat(mc.hudIngame, Math.max(0.0f, Math.min(1.0f, 1.0f - b)));
                        } catch (Throwable ignored) {
                        }
                    }
                    renderFrame(mc);
                    saveFramebufferPng(manifest.width, manifest.height, Path.of(shot.out));
                    if (shot.screen != null && !shot.screen.isEmpty()) {
                        mc.displayScreen(null);
                    }

                    if (mc.activeCamera != null) {
                        entry.put("actual_camera", List.of(
                                mc.activeCamera.getX(1.0f),
                                mc.activeCamera.getY(1.0f),
                                mc.activeCamera.getZ(1.0f),
                                mc.activeCamera.getYRot(1.0f),
                                mc.activeCamera.getXRot(1.0f)
                        ));
                        entry.put("actual_fov", mc.activeCamera.getFov());
                        entry.put("world_fov_degrees", (int) (mc.activeCamera.getFov() * 100.0 + 30.0));
                    }
                    if (mc.currentWorld != null) {
                        entry.put("world_time", mc.currentWorld.getWorldTime());
                    }
                }
                entry.put("brightness", GameSettings.BRIGHTNESS.get());
                entry.put("gamma", GameSettings.GAMMA.get());
                entry.put("gui_scale", mc.resolution.getScale());
                entry.put("elapsed_ms", (System.nanoTime() - t0) / 1e6);
                results.add(entry);
            }
        } finally {
            try {
                if (mc.currentWorld != null) {
                    mc.changeWorld(null);
                }
            } catch (Throwable ignored) {}
            try {
                window.free();
            } catch (Throwable ignored) {}
        }

        report.put("shots", results);
        String jsonText = gson.toJson(report);
        if (reportPath != null) {
            Files.createDirectories(reportPath.toAbsolutePath().getParent());
            Files.writeString(reportPath, jsonText + "\n", StandardCharsets.UTF_8);
        } else {
            System.out.println("__BTA_VISUAL_ORACLE_JSON_BEGIN__");
            System.out.println(jsonText);
            System.out.println("__BTA_VISUAL_ORACLE_JSON_END__");
        }
    }
}
