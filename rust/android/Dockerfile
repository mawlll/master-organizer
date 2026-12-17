# Compilatore dell'app Android di Organizer (APK). Solo per costruire: niente servizi, niente porte.
# JDK 17 + SDK + NDK + Rust con i target Android + cargo-ndk. Strumenti fissati per impronta.
FROM eclipse-temurin:17-jdk-jammy
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates unzip git gcc libc6-dev make pkg-config \
    && rm -rf /var/lib/apt/lists/*
RUN useradd -m costruttore && mkdir -p /target /opt/android && chown -R costruttore:costruttore /target /opt/android
USER costruttore
ENV ANDROID_HOME=/opt/android ANDROID_SDK_ROOT=/opt/android PATH=/home/costruttore/.cargo/bin:/opt/android/cmdline-tools/latest/bin:$PATH CARGO_TARGET_DIR=/target
ARG CLT_URL=https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip
ARG CLT_SHA=2d2d50857e4eb553af5a6dc3ad507a17adf43d115264b1afc116f95c92e5e258
RUN curl -fsSL -o /tmp/clt.zip "$CLT_URL" && echo "$CLT_SHA  /tmp/clt.zip" | sha256sum -c - \
    && mkdir -p /opt/android/cmdline-tools && unzip -q /tmp/clt.zip -d /opt/android/cmdline-tools \
    && mv /opt/android/cmdline-tools/cmdline-tools /opt/android/cmdline-tools/latest && rm /tmp/clt.zip
RUN yes | sdkmanager --licenses >/dev/null && sdkmanager "platform-tools" "platforms;android-35" "build-tools;35.0.0" "ndk;27.2.12479018" >/dev/null
ENV ANDROID_NDK_HOME=/opt/android/ndk/27.2.12479018
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --profile minimal --default-toolchain 1.100.1 -c clippy \
    -t aarch64-linux-android -t armv7-linux-androideabi -t x86_64-linux-android
RUN cargo install -q --locked cargo-ndk
# Gradle (per l'app Kotlin), fissato per impronta
ARG GRADLE_URL=https://services.gradle.org/distributions/gradle-8.11.1-bin.zip
ARG GRADLE_SHA=f397b287023acdba1e9f6fc5ea72d22dd63669d59ed4a289a29b1a76eee151c6
RUN curl -fsSL -o /tmp/gradle.zip "$GRADLE_URL" && echo "$GRADLE_SHA  /tmp/gradle.zip" | sha256sum -c - \
    && unzip -q /tmp/gradle.zip -d /opt/android && rm /tmp/gradle.zip
ENV PATH=/opt/android/gradle-8.11.1/bin:$PATH GRADLE_OPTS=-Dorg.gradle.daemon=false
# la cache di Gradle e' un volume: la cartella esiste gia' cosi' il volume nasce del costruttore
RUN mkdir -p /home/costruttore/.gradle
WORKDIR /src/rust
