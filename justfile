# The file's own table of contents: bare `just` renders the list.
default:
    @just --list

# Install necroproc for this machine — native-CPU codegen, inline so the flag never leaks.
install:
    RUSTFLAGS="-C target-cpu=native" cargo install --path . --bin necroproc

# Run the repo's internal test spirit — any args ride through.
poltergeist *args:
    cargo run --bin poltergeist -- {{args}}
