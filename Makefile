TARGET := aarch64-unknown-none
KERNEL := target/$(TARGET)/release/nova-kernel

.PHONY: build run clean

build:
	rustup target add $(TARGET)
	cargo build --release

run: build
	qemu-system-aarch64 -machine virt -cpu cortex-a57 -m 512M -nographic -kernel $(KERNEL)

clean:
	cargo clean
