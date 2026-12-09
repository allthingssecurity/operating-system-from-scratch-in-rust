/* Where each part of dunlin goes in memory. The firmware jumps to
   0x80200000, so our first instruction must be there. */
OUTPUT_ARCH(riscv)
ENTRY(_start)

SECTIONS
{
    . = 0x80200000;
    .text : {
        KEEP(*(.text.entry))  /* _start first, at exactly 0x80200000 */
        *(.text .text.*)      /* then the rest of our code */
    }
    .rodata : { *(.rodata .rodata.*) }  /* constants, such as "hello\n" */
    /* How to step back from each function to its caller: a debugger
       needs these tables to print a backtrace. */
    .eh_frame : { *(.eh_frame) }
    .data : { *(.data .data.*) *(.sdata .sdata.*) }  /* variables */
    .bss : { *(.bss .bss.*) *(.sbss .sbss.*) }  /* zeroed variables */

    . = ALIGN(16);
    . = . + 16K;              /* 16 KiB of stack, which grows down... */
    stack_top = .;            /* ...from here */
}
