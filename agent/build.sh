#!/bin/sh
# Сборка агента «Следить за плавностью игры»: core/assets/axel-agent.jar.
# Нужен JDK 17+ (javac и jar). Сборка повторяемая: одинаковый исходник даёт одинаковый jar,
# CI проверяет, что закоммиченный jar собран из этого исходника.
set -eu
cd "$(dirname "$0")"
BIN="${JAVA_HOME:+$JAVA_HOME/bin/}"
rm -rf out && mkdir -p out/classes
"${BIN}javac" --release 8 -nowarn -Xlint:-options -encoding UTF-8 -d out/classes src/axel/Agent.java
printf 'Manifest-Version: 1.0\nPremain-Class: axel.Agent\nAgent-Class: axel.Agent\n' > out/MANIFEST.MF
mkdir -p ../core/assets
"${BIN}jar" --create --date=2026-01-01T00:00:00Z --file ../core/assets/axel-agent.jar --manifest out/MANIFEST.MF -C out/classes .
rm -rf out
