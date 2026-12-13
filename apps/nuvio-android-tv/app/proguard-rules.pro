-keep,includedescriptorclasses class org.rustls.platformverifier.** { *; }
-keep class com.nuvio.tv.bridge.** { *; }
-keepclassmembers class com.nuvio.tv.bridge.NuvioNativeBridge$Callback {
    public void onRpcResult(java.lang.String, boolean, java.lang.String);
    public void onEvent(java.lang.String, java.lang.String);
}
-keepclassmembers class com.nuvio.tv.model.** { *; }
-dontwarn kotlinx.serialization.**
