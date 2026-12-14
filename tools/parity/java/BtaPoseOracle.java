import java.io.InputStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.HashMap;
import java.util.Map;
import java.util.UUID;
import net.minecraft.client.entity.player.PlayerRemote;
import net.minecraft.client.render.entity.*;
import net.minecraft.client.render.renderer.GLRenderer;
import net.minecraft.core.entity.Entity;
import net.minecraft.core.entity.Mob;
import net.minecraft.core.entity.animal.*;
import net.minecraft.core.entity.monster.*;
import net.minecraft.core.entity.player.Player;
import net.minecraft.core.entity.vehicle.EntityMinecart;
import net.minecraft.core.item.ItemStack;
import net.minecraft.core.world.ICarriable;
import net.minecraft.core.world.data.SynchedEntityData;
import org.joml.Matrix4f;
import org.joml.Vector3d;
import org.joml.Vector3dc;
import org.useless.dragonfly.data.entity.mojang.Bone;
import org.useless.dragonfly.data.entity.mojang.EntityGeometryMojangData;
import org.useless.dragonfly.models.entity.StaticEntityModel;
import org.useless.dragonfly.models.entity.mojang.StaticEntityModelMojang;
import sun.misc.Unsafe;

/**
 * Runs the pinned renderers' own preRenderTransform and setupAnimations code and
 * prints `case bone m00..m33` (column major): root matrix times bone matrix.
 * No GL context is created; entities are allocated without their constructors.
 */
@SuppressWarnings({"unchecked", "removal"})
public class BtaPoseOracle {
    static Unsafe unsafe;
    static final float PT = 0.25f;

    static Field field(Class<?> c, String name) throws Exception {
        for (; c != null; c = c.getSuperclass()) {
            try {
                Field f = c.getDeclaredField(name);
                return f;
            } catch (NoSuchFieldException ignored) {
            }
        }
        throw new NoSuchFieldException(name);
    }

    static void put(Object o, String name, Object v) throws Exception {
        Field f = field(o.getClass(), name);
        long at = unsafe.objectFieldOffset(f);
        Class<?> t = f.getType();
        if (t == float.class) unsafe.putFloat(o, at, ((Number) v).floatValue());
        else if (t == double.class) unsafe.putDouble(o, at, ((Number) v).doubleValue());
        else if (t == int.class) unsafe.putInt(o, at, ((Number) v).intValue());
        else if (t == boolean.class) unsafe.putBoolean(o, at, (Boolean) v);
        else unsafe.putObject(o, at, v);
    }

    static Object get(Object o, String name) throws Exception {
        Field f = field(o.getClass(), name);
        return unsafe.getObject(o, unsafe.objectFieldOffset(f));
    }

    /** The pinned model with its bone matrices readable and nothing drawn. */
    static class PoseModel extends StaticEntityModelMojang {
        PoseModel(String id) { super(EntityGeometryMojangData.Cache.getGeometry(id), 0); }
        Matrix4f bone(Bone b) {
            Matrix4f m = new Matrix4f();
            boneTransform(b, m);
            return m;
        }
        @Override public void render() {}
    }

    // Subclasses replace lookups that would need a world, never any pose maths.
    static class P extends PlayerRemote {
        boolean left; ICarriable carried; ItemStack held; float bed;
        P() { super(null, null, null); }
        @Override public boolean isLeftHanded() { return left; }
        @Override public ICarriable getHeldObject() { return carried; }
        @Override public ItemStack getHeldItem() { return held; }
        @Override public boolean isDwarf() { return false; }
        @Override public boolean isAlive() { return true; }
        @Override public float getBedOrientationInDegrees() { return bed; }
    }
    static class Z extends MobZombie {
        Z() { super(null); }
        @Override public ItemStack getHeldItem() { return null; }
    }
    static class S extends MobSkeleton {
        S() { super(null); }
        @Override public ItemStack getHeldItem() { return null; }
    }
    static class W extends MobWolf {
        boolean sit; float shake;
        W() { super(null); }
        @Override public boolean isWolfSitting() { return sit; }
        @Override public boolean isWolfAngry() { return false; }
        @Override public boolean isWolfTamed() { return false; }
        @Override public float getShakeAngle(float pt, float off) { return 0f; }
        @Override public float getInterestedAngle(float pt) { return 0f; }
        @Override public ItemStack getArmorItem() { return null; }
    }
    static class C extends EntityMinecart {
        Vector3d pos, fore, back;
        C() { super(null); }
        @Override public byte getType() { return 0; }
        @Override public Vector3dc getPos(double x, double y, double z) { return pos; }
        @Override public Vector3dc getPosOffs(double x, double y, double z, double s) { return s > 0 ? fore : back; }
    }

    @SuppressWarnings("unchecked")
    static <T> T make(Class<T> c) throws Exception {
        T e = (T) unsafe.allocateInstance(c);
        SynchedEntityData data = new SynchedEntityData();
        data.define(0, (byte) 0, Byte.class);
        data.define(16, (byte) 0, Byte.class);
        data.define(17, (byte) 0, Byte.class);
        put(e, "entityData", data);
        return e;
    }

    static void walk(Mob m) throws Exception {
        // Distinct old/new samples at partial tick 0.25.
        put(m, "walkAnimPos", 3.7f);
        put(m, "walkAnimSpeed", 0.8f);
        put(m, "walkAnimSpeedO", 0.6f);
        put(m, "tickCount", 37);
        put(m, "yBodyRotO", 40f); put(m, "yBodyRot", 44f);
        put(m, "yRotO", 60f); put(m, "yRot", 64f);
        put(m, "xRotO", -15f); put(m, "xRot", -11f);
    }

    static void swing(Mob m, float prev, float now) throws Exception {
        put(m, "prevSwingProgress", prev);
        put(m, "swingProgress", now);
    }

    static Method method(Class<?> c, String name, int args, Class<?> first) {
        for (; c != null; c = c.getSuperclass())
            for (Method m : c.getDeclaredMethods())
                if (m.getName().equals(name) && m.getParameterCount() == args && !m.isBridge()
                        && m.getParameterTypes()[0].isAssignableFrom(first)) {
                    m.setAccessible(true);
                    return m;
                }
        throw new IllegalStateException(name);
    }

    static void print(String label, String bone, Matrix4f m) {
        StringBuilder s = new StringBuilder(label).append(' ').append(bone);
        for (float v : m.get(new float[16])) s.append(' ').append(v);
        System.out.println(s);
    }

    static void dump(String label, EntityRenderer<?> r, Entity e, String modelId, String local) throws Exception {
        PoseModel model = new PoseModel(modelId);
        ((Map<String, StaticEntityModel>) get(r, "modelMap")).put(local, model);
        Matrix4f root = GLRenderer.modelM4f();
        root.identity();
        method(r.getClass(), "preRenderTransform", 6, e.getClass()).invoke(r, e, 0.0, 0.0, 0.0, 0f, PT);
        Matrix4f base = new Matrix4f(root);
        method(r.getClass(), "getAndSetupModelForLayer", 4, e.getClass()).invoke(r, e, 1f, PT, 0);
        for (Bone b : model.data.bones.values()) {
            print(label, b.name, new Matrix4f(base).mul(model.bone(b)));
        }
    }

    static P player() throws Exception {
        P p = make(P.class);
        put(p, "playerConfig", new Player.PlayerConfig());
        put(p, "uuid", new UUID(1, 2));
        walk(p);
        return p;
    }

    static void player(String label, P p) throws Exception {
        dump(label, new MobRendererPlayer(), p, "geometry.player.base.steve", "main");
    }

    static void cart(String label, double yaw, float pitch, int hit, int damage, Vector3d pos, Vector3d fore, Vector3d back) throws Exception {
        C c = make(C.class);
        c.pos = pos; c.fore = fore; c.back = back;
        put(c, "xRot", pitch); put(c, "xRotO", pitch);
        put(c, "timeSinceHit", hit); put(c, "currentDamage", damage); put(c, "hurtDirection", -1);
        Matrix4f[] seen = new Matrix4f[1];
        EntityRendererMinecart r = new EntityRendererMinecart() {
            @Override protected void bindTexture(String path) {}
        };
        PoseModel m = new PoseModel("geometry.minecart") {
            @Override public void render() { seen[0] = new Matrix4f(GLRenderer.modelM4f()); }
        };
        ((Map<String, StaticEntityModel>) get(r, "modelMap")).put("main", m);
        GLRenderer.modelM4f().identity();
        r.render(null, c, 0, 0, 0, (float) yaw, PT);
        print(label, "root", seen[0]);
    }

    public static void main(String[] args) throws Exception {
        Field u = Unsafe.class.getDeclaredField("theUnsafe");
        u.setAccessible(true);
        unsafe = (Unsafe) u.get(null);
        for (String f : new String[] {"player/player", "zombie/zombie", "skeleton/skeleton", "humanoid",
                "creeper/creeper", "pig/pig", "cow/cow", "sheep/sheep", "chicken/chicken", "wolf/wolf",
                "deer/deer", "spider/spider", "squid/squid", "scorpion/scorpion", "minecart/minecart",
                "slime/slime"}) {
            try (InputStream in = EntityGeometryMojangData.class.getResourceAsStream(
                    "/assets/minecraft/models/entity/" + f + ".geo.json")) {
                EntityGeometryMojangData.Cache.loadModelsFromResource(in);
            }
        }
        ICarriable box = (ICarriable) java.lang.reflect.Proxy.newProxyInstance(
                BtaPoseOracle.class.getClassLoader(), new Class<?>[] {ICarriable.class}, (a, b, c) -> null);
        ItemStack stack = (ItemStack) unsafe.allocateInstance(ItemStack.class);

        player("player_walk", player());
        P p = player(); p.vehicle = make(MobPig.class); player("player_mounted", p);
        p = player(); swing(p, 0.25f, 0.5f); player("player_swing", p);
        p = player(); swing(p, 0.25f, 0.5f); p.left = true; p.held = stack; player("player_swing_left_item", p);
        p = player(); p.held = stack; player("player_item", p);
        p = player(); put(p, "sneaking", true); player("player_sneak", p);
        p = player(); p.carried = box; swing(p, 0.25f, 0.5f); player("player_carry", p);
        p = player(); p.carried = box; put(p, "sneaking", true); player("player_carry_sneak", p);
        p = player(); put(p, "deathTime", 6); player("player_dead", p);
        for (int d = 0; d < 4; d++) {
            p = player();
            put(p, "sleeping", true);
            p.bed = new float[] {90, 0, 270, 180}[d];
            put(p, "sleepOffX", new float[] {0, 1.8f, 0, -1.8f}[d]);
            put(p, "sleepOffZ", new float[] {-1.8f, 0, 1.8f, 0}[d]);
            player("player_sleep_" + d, p);
        }
        MobZombie z = make(Z.class); walk(z); swing(z, 0.25f, 0.5f);
        dump("zombie", new MobRendererZombie(0.5f), z, "geometry.zombie", "main");
        // MobSkeleton's static initializer only wraps the registered bow.
        net.minecraft.core.item.Items.TOOL_BOW =
                (net.minecraft.core.item.Item) unsafe.allocateInstance(net.minecraft.core.item.Item.class);
        net.minecraft.core.item.Item.itemsList[0] = net.minecraft.core.item.Items.TOOL_BOW;
        MobSkeleton s = make(S.class); walk(s);
        dump("skeleton", new MobRendererSkeleton(0.5f), s, "geometry.skeleton", "main");
        MobSnowman n = make(MobSnowman.class); walk(n);
        dump("snowman", new MobRendererSnowman(0.5f), n, "geometry.humanoid", "main");
        MobCreeper c = make(MobCreeper.class); walk(c);
        dump("creeper", new MobRendererCreeper(0.5f), c, "geometry.creeper", "main");
        put(c, "lastActiveTime", 22); put(c, "timeSinceIgnited", 23);
        dump("creeper_fuse", new MobRendererCreeper(0.5f), c, "geometry.creeper", "main");
        MobCow w = make(MobCow.class); walk(w);
        dump("cow", new MobRendererQuadruped<MobCow>(0.5f), w, "geometry.cow", "main");
        MobPig g = make(MobPig.class); walk(g);
        MobChicken k = make(MobChicken.class); walk(k);
        put(k, "flap", 1.5f); put(k, "oFlap", 1.1f); put(k, "flapSpeed", 0.7f); put(k, "oFlapSpeed", 0.6f);
        dump("chicken", new MobRendererChicken(0.3f), k, "geometry.chicken", "main");
        W wolf = make(W.class); walk(wolf);
        dump("wolf", new MobRendererWolf(0.5f), wolf, "geometry.wolf", "main");
        wolf.sit = true;
        dump("wolf_sit", new MobRendererWolf(0.5f), wolf, "geometry.wolf", "main");
        MobSpider sp = make(MobSpider.class); walk(sp);
        dump("spider", new MobRendererSpider(1f), sp, "geometry.spider", "main");
        MobScorpion sc = make(MobScorpion.class); walk(sc);
        dump("scorpion", new MobRendererScorpion(1f), sc, "geometry.scorpion", "main");
        for (int size : new int[] {1, 2, 4}) {
            MobSlime slime = make(MobSlime.class); walk(slime);
            ((SynchedEntityData) get(slime, "entityData")).set(16, (byte) size);
            put(slime, "oSquish", 0.6f); put(slime, "squish", 0.36f);
            dump("slime_jump_" + size, new MobRendererSlime(0.25f), slime, "geometry.slime", "main");
            put(slime, "oSquish", -0.3f); put(slime, "squish", -0.18f);
            dump("slime_land_" + size, new MobRendererSlime(0.25f), slime, "geometry.slime", "main");
        }

        cart("cart_hit", 30, 0, 9, 25, null, null, null);
        cart("cart_free", 200, 12, 0, 0, null, null, null);
        cart("cart_slope", 0, 0, 5, 10, new Vector3d(0.1, 0.5, 0.2), new Vector3d(0.31, 0.71, 0.2),
                new Vector3d(-0.11, 0.29, 0.2));
    }
}
