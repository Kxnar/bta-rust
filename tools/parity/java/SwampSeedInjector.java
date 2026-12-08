import com.sun.jdi.*;
import com.sun.jdi.event.*;
import com.sun.jdi.request.EventRequest;
import java.io.*;

/**
 * Run BtaOracle with deterministic swamp trees.
 *
 * WorldFeatureTreeShapeSwamp draws hanging leaves and algae from an unseeded
 * {@code new Random()}, so the pinned JAR is nondeterministic there. At each
 * {@code place(world, random, x, y, z)} this debugger reseeds that private
 * Random with the native position seed {@code chunkSeed(x, z) ^ y}. No other
 * debuggee state is touched.
 */
class SwampSeedInjector {
    private static final String SWAMP = "net.minecraft.core.world.generate.feature.tree.WorldFeatureTreeShapeSwamp";

    public static void main(String[] args) throws Exception {
        var connector = Bootstrap.virtualMachineManager().defaultConnector();
        var config = connector.defaultArguments();
        config.get("options").setValue("-Xmx1g -XX:-UsePerfData -cp \"" + System.getProperty("java.class.path") + "\"");
        var main = new StringBuilder("BtaOracle");
        for (String arg : args) main.append(" \"").append(arg).append('"');
        config.get("main").setValue(main.toString());
        var vm = connector.launch(config);
        var process = vm.process();
        var stdout = forward(process.getInputStream(), System.out);
        var stderr = forward(process.getErrorStream(), System.err);
        var events = vm.eventRequestManager();
        var prepare = events.createClassPrepareRequest();
        prepare.addClassFilter(SWAMP);
        prepare.setSuspendPolicy(EventRequest.SUSPEND_EVENT_THREAD);
        prepare.enable();
        vm.resume();
        try {
            for (;;) {
                var batch = vm.eventQueue().remove();
                for (var e : batch) {
                    if (e instanceof ClassPrepareEvent loaded) {
                        var bp = events.createBreakpointRequest(
                            loaded.referenceType().methodsByName("place").get(0).location());
                        bp.setSuspendPolicy(EventRequest.SUSPEND_EVENT_THREAD);
                        bp.enable();
                    } else if (e instanceof BreakpointEvent bp) {
                        var frame = bp.thread().frame(0);
                        var argv = frame.getArgumentValues();
                        int x = ((IntegerValue) argv.get(2)).value();
                        int y = ((IntegerValue) argv.get(3)).value();
                        int z = ((IntegerValue) argv.get(4)).value();
                        long seed = (x * 341873128712L + z * 132897987541L) ^ y;
                        var random = member(frame.thisObject(), "treeRand");
                        var atomic = member(random, "seed");
                        atomic.setValue(atomic.referenceType().fieldByName("value"),
                            vm.mirrorOf((seed ^ 0x5deece66dL) & ((1L << 48) - 1)));
                    }
                }
                batch.resume();
            }
        } catch (VMDisconnectedException finished) {
            stdout.join();
            stderr.join();
            System.exit(process.waitFor());
        }
    }

    static ObjectReference member(ObjectReference object, String name) {
        return (ObjectReference) object.getValue(object.referenceType().fieldByName(name));
    }

    static Thread forward(InputStream input, OutputStream output) {
        var t = new Thread(() -> {
            try (input) {
                input.transferTo(output);
                output.flush();
            } catch (IOException ex) {
                throw new UncheckedIOException(ex);
            }
        });
        t.start();
        return t;
    }
}
