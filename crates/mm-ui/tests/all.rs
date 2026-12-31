//! mm-ui's integration tests, in one test binary. mm-ui links Rune, and each test binary is a
//! full debug link of it (about 800 MB), so separate binaries per file fill CI's disk.

mod common;

mod board;
mod canvas;
mod catalog;
mod export;
mod fenced;
mod garbage;
mod kit;
mod messages;
mod render;
mod surfaces;
mod table;
