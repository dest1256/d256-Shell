buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("com.android.tools.build:gradle:9.5.2")
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.2.10")
    }
}

allprojects {
    repositories {
        google()
        mavenCentral()
    }
    // Jackson (Tauri asks for 2.15) names classes of Android 8 from 2.14 on and then dies at start on Android 7:
    // the 2.13 line is the last one made for it
    configurations.all {
        resolutionStrategy.force(
            "com.fasterxml.jackson.core:jackson-databind:2.13.5",
            "com.fasterxml.jackson.core:jackson-core:2.13.5",
            "com.fasterxml.jackson.core:jackson-annotations:2.13.5",
            "com.fasterxml.jackson.datatype:jackson-datatype-json-org:2.13.5",
        )
    }
}

tasks.register("clean").configure {
    delete("build")
}

