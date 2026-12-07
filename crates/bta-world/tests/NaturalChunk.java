import com.google.gson.Gson;
import net.minecraft.client.world.WorldClient;
import net.minecraft.core.world.Dimension;
import net.minecraft.core.world.biome.Biome;
import net.minecraft.core.world.chunk.provider.ChunkProvider;
import net.minecraft.core.world.pos.ChunkPosc;
import net.minecraft.core.world.save.LevelStorage;
import net.minecraft.core.world.save.LevelStorageDummy;
import net.minecraft.core.world.settings.WorldConfiguration;
import net.minecraft.core.world.type.WorldTypeGroups;
import net.minecraft.core.world.type.WorldTypes;
import org.useless.seedviewer.bta.worldloader.ChunkLoaderEmpty;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.security.MessageDigest;
import java.util.HexFormat;
import java.util.Map;

/** Exercise world biome queries made while generating a previously unloaded glacier. */
class NaturalChunk {
    public static void main(String[] args) throws Exception {
        var output = System.out;
        System.setOut(System.err);
        Class.forName("org.useless.seedviewer.bta.BTAChunkProvider");
        var config = new WorldConfiguration();
        config.setNumericSeed(Long.parseLong(args[0]));
        config.setWorldTypeGroup(new WorldTypeGroups.Group(WorldTypes.OVERWORLD_DEFAULT));
        var world = new WorldClient(null, new LevelStorageDummy(), config, Dimension.OVERWORLD) {
            @Override protected void getInitialSpawnLocation(Biome biome) {}
            @Override protected ChunkProvider createChunkProvider(LevelStorage unused) {
                return new ChunkLoaderEmpty(this) {
                    @Override public boolean isChunkLoaded(ChunkPosc pos) { return false; }
                };
            }
        };
        var chunk = world.getWorldType().createChunkGenerator(world)
            .generate(Integer.parseInt(args[1]), Integer.parseInt(args[2]));
        var data = ByteBuffer.allocate(256 * 256 * 2).order(ByteOrder.LITTLE_ENDIAN);
        for (int y = 0; y < 256; y++)
            for (int z = 0; z < 16; z++)
                for (int x = 0; x < 16; x++)
                    data.putShort((short) chunk.getBlockID(x, y, z));
        var digest = MessageDigest.getInstance("SHA-256").digest(data.array());
        output.println(new Gson().toJson(Map.of("blocks_sha256", HexFormat.of().formatHex(digest),
                                                "height_map", chunk.heightMap)));
    }
}
