#!/usr/bin/env bash
# Замер работающего minip на macOS: средняя загрузка процессора за интервал и память
# (physical footprint — то же, что столбец «Память» в Мониторинге системы).
#   scripts/macos-measure.sh [секунд=30] [подпись]
# Перед замером ждёт 5 секунд (DELAY=…): плеер прячется, когда теряет фокус, поэтому
# после запуска покажите его (⌘Y) в нужном состоянии и не переключайтесь до сигнала.
set -euo pipefail
secs="${1:-30}"
label="${2:-minip}"
delay="${DELAY:-5}"
pid="$(pgrep -x minip | head -1)" || {
    echo "minip не запущен" >&2
    exit 1
}

# Процессорное время процесса в секундах: ps печатает его как [ч:]м:сс.сс.
cpu_time() {
    ps -o time= -p "$pid" | awk -F: '{ s = 0; for (i = 1; i <= NF; i++) s = s * 60 + $i; print s }'
}

echo "Через ${delay} с замер на ${secs} с: покажите плеер и не переключайтесь до сигнала."
sleep "$delay"
before="$(cpu_time)"
sleep "$secs"
after="$(cpu_time)"
summary="$(vmmap -summary "$pid" 2>/dev/null)"
footprint="$(awk '/^Physical footprint:/ { print $3 }' <<<"$summary")"
peak="$(awk '/^Physical footprint \(peak\):/ { print $4 }' <<<"$summary")"
# ps -M: заголовок и по строке на поток.
threads="$(($(ps -M -p "$pid" | wc -l) - 1))"
cpu="$(awk -v a="$before" -v b="$after" -v s="$secs" 'BEGIN { printf "%.1f", (b - a) / s * 100 }')"
printf '\a%s: CPU %s%% ядра, память %s (пик %s), потоков %s\n' \
    "$label" "$cpu" "$footprint" "$peak" "$threads"
