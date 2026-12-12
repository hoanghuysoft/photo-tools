# PhotoNative is the JNI boundary. R8 must not rename the class or its native
# methods: the exported symbols are Java_rs_phototools_PhotoNative_analyze and
# Java_rs_phototools_PhotoNative_export. The static initializer loads the library.
-keep class rs.phototools.PhotoNative {
    *;
}

# Any other native method (none today) keeps its JNI name.
-keepclasseswithmembernames,includedescriptorclasses class * {
    native <methods>;
}

# ViewModel is constructed reflectively by the default factory.
-keep class rs.phototools.ui.PhotoModel {
    <init>();
}

# Keep source lines in mapping.txt so a crash can be retraced.
-keepattributes SourceFile,LineNumberTable,Signature,InnerClasses,EnclosingMethod,*Annotation*
