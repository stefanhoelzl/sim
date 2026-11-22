//! The Zephyr `hello_world` image of the corpus on the full board: it boots through the clock
//! tree, PWR, FLASH, ICACHE and the GPIO and UART initialization, runs `main` and prints its banner and greeting
//! on the semihosting console (the image is built with the `semihost-console` snippet), then idles.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::path::PathBuf;

use sim_board_stm32u585::{Board, Full};
use sim_loader::Image;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

/// The image of `samples/hello_world` built for the B-U585I-IOT02A board, in the corpus cache (`/cache` inside
/// `./x env`; the first of the corpus builds in key order).
fn hello_world() -> PathBuf {
    let mut images: Vec<PathBuf> = std::fs::read_dir("/cache/corpus")
        .unwrap()
        .map(|d| d.unwrap().path().join("zephyr/sample.basic.helloworld.elf"))
        .filter(|p| p.is_file())
        .collect();
    images.sort();
    images.remove(0)
}

#[test]
fn hello_world_prints_its_greeting_on_the_console() {
    let elf = std::fs::read(hello_world()).unwrap();
    let mut board = Board::new(Full::new(), MemConsole::new());
    board.load(&Image::from_elf(&elf).unwrap()).unwrap();
    board
        .machine()
        .run_for(SimDuration::from_ps(20_000_000_000))
        .unwrap();
    let stdout = String::from_utf8(board.semihosting().console().stdout.clone()).unwrap();
    assert!(
        stdout.contains("Hello World! ") && stdout.contains("Booting Zephyr OS build"),
        "{stdout:?}"
    );
}
