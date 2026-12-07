package axel;

import java.io.BufferedWriter;
import java.io.FileOutputStream;
import java.io.OutputStreamWriter;
import java.lang.instrument.Instrumentation;
import java.lang.management.GarbageCollectorMXBean;
import java.lang.management.ManagementFactory;
import java.lang.management.MemoryUsage;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.charset.Charset;
import java.util.Collections;
import java.util.Map;
import java.util.Set;

/**
 * «Следить за плавностью игры» в Axel'. Подключается к игре флагом -javaagent (поэтому не лежит
 * в папке mods и не виден в списке модов) и раз в секунду пишет в файл: FPS, занятую и
 * доступную память Java и сколько миллисекунд Java потратила на сборку мусора.
 *
 * Агент ничего не меняет в игре: только читает. Любая ошибка внутри него тихо выключает запись,
 * но никогда не мешает игре запуститься.
 */
public final class Agent {
    private Agent() {}

    public static void premain(String args, Instrumentation inst) {
        try {
            start(args, inst);
        } catch (Throwable ignored) {
            // Игра важнее графика.
        }
    }

    public static void agentmain(String args, Instrumentation inst) {
        premain(args, inst);
    }

    private static void start(String out, Instrumentation inst) {
        if (out == null || out.isEmpty()) {
            return;
        }
        Thread t = new Thread(new Sampler(out, inst), "axel-smoothness");
        t.setDaemon(true);
        t.setPriority(Thread.MIN_PRIORITY);
        t.start();
    }

    static final class Sampler implements Runnable {
        private static final String[] CLASSES = {
            "net.minecraft.client.Minecraft", // официальные имена: Forge, NeoForge, 26.x
            "net.minecraft.class_310", // промежуточные имена Fabric и Quilt
        };
        private static final String[] NAMES = {"fps", "field_1738", "f_91021_"};

        private final String out;
        private final Instrumentation inst;
        private Field fps;
        private long gcBefore;

        Sampler(String out, Instrumentation inst) {
            this.out = out;
            this.inst = inst;
        }

        public void run() {
            BufferedWriter w = null;
            try {
                w = new BufferedWriter(new OutputStreamWriter(new FileOutputStream(out), Charset.forName("UTF-8")));
                w.write("t,fps,heap,heapmax,gc\n");
                w.flush();
                long start = System.nanoTime();
                gcBefore = gcTime();
                for (int tick = 0; ; tick++) {
                    Thread.sleep(1000);
                    // Класс игры ищем раз в 5 секунд первые 10 минут: он грузится не сразу.
                    if (fps == null && tick % 5 == 0 && tick < 600) {
                        fps = findFps();
                    }
                    MemoryUsage heap = ManagementFactory.getMemoryMXBean().getHeapMemoryUsage();
                    long gc = gcTime();
                    long secs = (System.nanoTime() - start) / 1000000000L;
                    w.write(secs + "," + readFps() + "," + (heap.getUsed() >> 20) + ","
                            + (heap.getMax() >> 20) + "," + Math.max(0, gc - gcBefore) + "\n");
                    w.flush();
                    gcBefore = gc;
                }
            } catch (Throwable ignored) {
                // Файл недоступен или игра закрывается: просто перестаём писать.
            } finally {
                if (w != null) {
                    try {
                        w.close();
                    } catch (Throwable ignored) {
                        // Нечего делать.
                    }
                }
            }
        }

        private int readFps() {
            if (fps == null) {
                return -1;
            }
            try {
                int v = fps.getInt(null);
                return v >= 0 && v < 10000 ? v : -1;
            } catch (Throwable e) {
                fps = null;
                return -1;
            }
        }

        private static long gcTime() {
            long sum = 0;
            for (GarbageCollectorMXBean b : ManagementFactory.getGarbageCollectorMXBeans()) {
                long t = b.getCollectionTime();
                if (t > 0) {
                    sum += t;
                }
            }
            return sum;
        }

        private Field findFps() {
            for (Class<?> c : inst.getAllLoadedClasses()) {
                String n = c.getName();
                for (String want : CLASSES) {
                    if (want.equals(n)) {
                        Field f = pick(c);
                        if (f != null) {
                            return f;
                        }
                    }
                }
            }
            return null;
        }

        /** Поле FPS: по известному имени, иначе единственное изменяемое статическое int. */
        private Field pick(Class<?> c) {
            Field only = null;
            int count = 0;
            try {
                for (Field f : c.getDeclaredFields()) {
                    int m = f.getModifiers();
                    if (!Modifier.isStatic(m) || Modifier.isFinal(m) || f.getType() != int.class) {
                        continue;
                    }
                    for (String name : NAMES) {
                        if (name.equals(f.getName())) {
                            return open(c, f);
                        }
                    }
                    only = f;
                    count++;
                }
                return count == 1 ? open(c, only) : null;
            } catch (Throwable e) {
                return null;
            }
        }

        /** Открыть чтение закрытого поля. На Java 9+ класс игры бывает в именованном модуле. */
        private Field open(Class<?> c, Field f) {
            try {
                Method getModule = Class.class.getMethod("getModule");
                Object target = getModule.invoke(c);
                Object me = getModule.invoke(Agent.class);
                Boolean named = (Boolean) target.getClass().getMethod("isNamed").invoke(target);
                if (named.booleanValue()) {
                    String pkg = c.getName().substring(0, c.getName().lastIndexOf('.'));
                    Class<?> module = Class.forName("java.lang.Module");
                    Method redefine = Instrumentation.class.getMethod("redefineModule",
                            module, Set.class, Map.class, Map.class, Set.class, Map.class);
                    redefine.invoke(inst, target, Collections.emptySet(), Collections.emptyMap(),
                            Collections.singletonMap(pkg, Collections.singleton(me)),
                            Collections.emptySet(), Collections.emptyMap());
                }
            } catch (Throwable ignored) {
                // Java 8: модулей нет, setAccessible справится сам.
            }
            try {
                f.setAccessible(true);
                f.getInt(null);
                return f;
            } catch (Throwable e) {
                return null;
            }
        }
    }
}
