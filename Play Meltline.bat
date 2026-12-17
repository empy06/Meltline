@echo off
title Project Meltline
cd /d "%~dp0"
echo Starting Project Meltline. This can take a few minutes if the game has changed since last time.
echo Keep this window open while you play. It closes by itself when you quit the game.
echo.
cargo run --release -p meltline -- --skip 5 %*
if not "%errorlevel%"=="0" (
    echo.
    echo Something went wrong. Copy the text above and send it to Claude.
    pause
)
