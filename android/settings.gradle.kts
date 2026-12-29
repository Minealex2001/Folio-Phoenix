pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode = RepositoriesMode.FAIL_ON_PROJECT_REPOS
    repositories {
        google()
        // Maven Central answers 429 («Too Many Requests») to the machines of GitHub for the big files of Robolectric. The
        // copy that Google hosts has the same ones. Only the tests use it: nothing of that group goes in the app.
        exclusiveContent {
            forRepository { maven("https://maven-central.storage-download.googleapis.com/maven2/") }
            filter { includeGroup("org.robolectric") }
        }
        mavenCentral()
    }
}

rootProject.name = "Folio"
include(":app")
