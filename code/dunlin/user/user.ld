/* Where a user program's parts go. Every program starts at 0x40000000,
   in its own address space; each part on its own page, so each page
   gets one set of permissions. */
OUTPUT_ARCH(riscv)
ENTRY(_start)

SECTIONS
{
    . = 0x40000000;
    .text : {
        KEEP(*(.text.entry))      /* _start first */
        *(.text .text.*)
    }
    . = ALIGN(4K);
    .rodata : { *(.rodata .rodata.*) *(.srodata .srodata.*) }
    . = ALIGN(4K);
    .data : { *(.data .data.*) *(.sdata .sdata.*) }
    .bss : { *(.bss .bss.*) *(.sbss .sbss.*) }
    /DISCARD/ : { *(.eh_frame) *(.eh_frame_hdr) }
}
