# jellypilot_player.cpp binds native methods by symbol and calls back through
# FindClass/GetMethodID. ThrowNew also looks up the String constructor.
-keep class io.github.hewel.jellypilot.player.MpvJni { native <methods>; }
-keep interface io.github.hewel.jellypilot.player.MpvJni$NativeListener { *; }
-keep class io.github.hewel.jellypilot.player.PlayerHostException {
    public <init>(java.lang.String);
}
