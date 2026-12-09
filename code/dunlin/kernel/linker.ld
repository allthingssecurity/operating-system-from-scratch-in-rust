/* Where each part of dunlin goes in memory. The firmware jumps to
   0x80200000, so our first instruction must be there. Each part
   starts on a 4 KiB boundary, so a page holds one kind only. */
OUTPUT_ARCH(riscv)
ENTRY(_start)

SECTIONS
{
    . = 0x80200000;
    kernel_start = .;
    .text : {
        KEEP(*(.text.entry))  /* _start first, at exactly 0x80200000 */
        *(.text .text.*)      /* then the rest of our code */
    }
    . = ALIGN(4K);
    text_end = .;             /* code above: read and run */
    .rodata : { *(.rodata .rodata.*) }  /* constants, such as "hello\n" */
    /* How to step back from each function to its caller: a debugger
       needs these tables to print a backtrace. */
    .eh_frame : { *(.eh_frame) }
    /* The user programs: the kernel copies these pages for each one
       and never runs them here, so they sit with the constants. */
    . = ALIGN(4K);
    user_start = .;
    .user : { *(.user.text) *(.user.rodata) }
    . = ALIGN(4K);
    user_end = .;
    rodata_end = .;           /* constants above: read only */
    .data : { *(.data .data.*) *(.sdata .sdata.*) }  /* variables */
    .bss : { *(.bss .bss.*) *(.sbss .sbss.*) }  /* zeroed variables */

    . = ALIGN(16);
    /* Chapter 10: 64 KiB (it was 16). smoltcp's poll, built without
       optimisation, needs more than 16 KiB of stack on its own. */
    . = . + 64K;              /* 64 KiB of stack, which grows down... */
    stack_top = .;            /* ...from here */
    . = ALIGN(4K);
    kernel_end = .;           /* variables and stack: read and write */
}
