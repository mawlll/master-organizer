// Organizer per Android: un modulo solo (app). Il nucleo in Rust arriva gia' compilato in
// app/src/main/jniLibs (vedi costruisci.sh).
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "Organizer"
include(":app")
