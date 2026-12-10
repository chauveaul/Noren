#!/bin/sh
# Continuous JSON (waybar-mpris style).
i=0; while [ $i -lt 3 ]; do i=$((i+1)); echo "{\"text\": \"tick $i\"}"; sleep 0.1; done; sleep 30
