# Run 1's UART echo (../../README.md, "Run 1"), a Zephyr application.
cmake_minimum_required(VERSION 3.20.0)
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(run1_echo)

target_sources(app PRIVATE src/main.c ../common/run1.c)
target_include_directories(app PRIVATE ../common)
