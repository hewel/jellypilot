# libjnidispatch resolves JNA classes, methods and fields by name. The Android
# AAR includes an optional desktop window adapter that Android never loads.
-keep class com.sun.jna.** { *; }
-dontwarn java.awt.Component
-dontwarn java.awt.GraphicsEnvironment
-dontwarn java.awt.HeadlessException
-dontwarn java.awt.Window

# UniFFI uses Native.register, @Structure.FieldOrder and callback interfaces.
# These are the native ABI; ordinary generated SDK code can still be optimized.
-keepclasseswithmembers class io.github.hewel.jellypilot.ffi.** { native <methods>; }
-keep class io.github.hewel.jellypilot.ffi.** extends com.sun.jna.Structure { *; }
-keep class io.github.hewel.jellypilot.ffi.** implements com.sun.jna.Callback { *; }
