# R8 rules for release builds (Flutter's Gradle plugin adds this file).

# WorkManager opens its Room database by reflection on the generated
# WorkDatabase_Impl's no-argument constructor. Without this, release builds
# crash at launch in androidx.startup.InitializationProvider
# ("NoSuchMethodException: androidx.work.impl.WorkDatabase_Impl.<init> []",
# docs/qa/2026-12-04-v1/android).
-keep class * extends androidx.room.RoomDatabase { <init>(); }
