package org.lwjgl.opengl;

import java.nio.ByteBuffer;

/** No-op GL entry points, so pinned classes load and pose models without a context. */
public class GL41 {
    public static int glGenVertexArrays() { return 1; }
    public static void glGenVertexArrays(int[] out) {}
    public static int glGenBuffers() { return 1; }
    public static void glGenBuffers(int[] out) {}
    public static void glBindVertexArray(int id) {}
    public static void glBindBuffer(int target, int id) {}
    public static void glBufferData(int target, ByteBuffer data, int usage) {}
    public static void glVertexAttribPointer(int i, int n, int type, boolean norm, int stride, long at) {}
    public static void glEnableVertexAttribArray(int i) {}
    public static void glDisableVertexAttribArray(int i) {}
    public static void glEnable(int cap) {}
    public static void glDisable(int cap) {}
    public static void glDepthFunc(int f) {}
    public static void glCullFace(int f) {}
    public static void glBlendFunc(int s, int d) {}
    public static void glFrontFace(int f) {}
    public static void glColorMask(boolean r, boolean g, boolean b, boolean a) {}
    public static void glDepthMask(boolean on) {}
    public static void glPolygonOffset(float factor, float units) {}
}
