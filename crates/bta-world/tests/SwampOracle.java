import com.sun.jdi.*;
import com.sun.jdi.event.*;
import com.sun.jdi.request.EventRequest;
import java.io.*;
import java.util.ArrayList;

/** Observe the game's independent swamp-tree seeds. The debuggee is never modified. */
class SwampOracle {
    public static void main(String[] args) throws Exception {
        var connector = Bootstrap.virtualMachineManager().defaultConnector();
        var config = connector.defaultArguments();
        config.get("options").setValue("-cp \"" + System.getProperty("java.class.path") + "\"");
        config.get("main").setValue("\"" + args[0] + "\" decorated OVERWORLD_DEFAULT "
            + String.join(" ", java.util.Arrays.copyOfRange(args, 1, args.length)));
        var vm = connector.launch(config);
        var process = vm.process();
        var stdout = forward(process.getInputStream(), System.out);
        var stderr = forward(process.getErrorStream(), System.err);
        var events = vm.eventRequestManager();
        var prepare = events.createClassPrepareRequest();
        prepare.addClassFilter("net.minecraft.core.world.generate.feature.tree.WorldFeatureTreeShapeSwamp");
        prepare.setSuspendPolicy(EventRequest.SUSPEND_EVENT_THREAD);
        prepare.enable();
        var seeds = new ArrayList<Long>();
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
                        var tree = bp.thread().frame(0).thisObject();
                        var random = member(tree, "treeRand");
                        var atomic = member(random, "seed");
                        var state =
                            (LongValue) atomic.getValue(atomic.referenceType().fieldByName("value"));
                        seeds.add(state.value() ^ 0x5deece66dL);
                    }
                }
                batch.resume();
            }
        } catch (VMDisconnectedException finished) {
            stdout.join();
            stderr.join();
            if (process.waitFor() != 0 || seeds.isEmpty())
                throw new AssertionError("no swamp oracle result");
        }
        var out = new DataOutputStream(System.out);
        for (long seed : seeds) out.writeLong(seed);
        out.flush();
    }
    static ObjectReference member(ObjectReference object, String name) {
        return (ObjectReference) object.getValue(object.referenceType().fieldByName(name));
    }
    static Thread forward(InputStream input, OutputStream output) {
        var t = new Thread(() -> {
            try (input) {
                input.transferTo(output);
            } catch (IOException ex) {
                throw new UncheckedIOException(ex);
            }
        });
        t.start();
        return t;
    }
}
