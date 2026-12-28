ENTRY(_start)

MEMORY
{
  FLASH (rx)  : ORIGIN = {{flash_start}}, LENGTH = {{flash_size_hex}}
  RAM   (rwx) : ORIGIN = {{ram_start}}, LENGTH = {{ram_size_hex}}
}

_estack = ORIGIN(RAM) + LENGTH(RAM);
_sidata = LOADADDR(.data);

SECTIONS
{
  .text :
  {
    KEEP(*(.text.init))
    *(.text*)
    *(.rodata*)
  } > FLASH

  .data :
  {
    _sdata = .;
    *(.data*)
    _edata = .;
  } > RAM AT > FLASH

  PROVIDE(__global_pointer$ = _sdata + 0x800);

  .bss (NOLOAD) :
  {
    _sbss = .;
    *(.bss*)
    *(COMMON)
    _ebss = .;
  } > RAM

  /DISCARD/ :
  {
    *(.comment)
    *(.note*)
  }
}
