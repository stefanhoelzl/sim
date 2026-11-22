# Headless build of one STM32CubeU5 example with arm-none-eabi-gcc.
# corpus/build.py extracts the inputs from the example's upstream STM32CubeIDE project
# (.project linked sources, .cproject include paths / defines / linker script) and passes them in;
# nothing in the upstream tree is modified and all outputs go to OUT.
#
#   make -f Makefile OUT=<dir> NAME=<elf name> SRCS="<abs .c/.s files>" INCS="<abs dirs>" \
#        DEFS="<symbols>" LDSCRIPT=<abs .ld> OPT=-O0

CROSS   ?= arm-none-eabi-
CC      := $(CROSS)gcc
OPT     ?= -O0
ARCH    := -mcpu=cortex-m33 -mthumb -mfpu=fpv5-sp-d16 -mfloat-abi=hard
# STM32CubeIDE defaults: newlib-nano, per-function sections, gc at link time.
CFLAGS  := $(ARCH) -std=gnu11 -g3 $(OPT) -ffunction-sections -fdata-sections -Wall -fstack-usage \
           --specs=nano.specs $(addprefix -D,$(DEFS)) $(addprefix -I,$(INCS))
ASFLAGS := $(ARCH) -g3 -x assembler-with-cpp --specs=nano.specs $(addprefix -D,$(DEFS))
LDFLAGS := $(ARCH) -T$(LDSCRIPT) --specs=nosys.specs --specs=nano.specs -static \
           -Wl,-Map=$(OUT)/$(NAME).map -Wl,--gc-sections -Wl,--start-group -lc -lm -Wl,--end-group

# Object names mirror the absolute source path under OUT/obj so equal basenames cannot collide.
OBJS := $(patsubst %,$(OUT)/obj%.o,$(SRCS))

$(OUT)/$(NAME).elf: $(OBJS)
	$(CC) $(OBJS) $(LDFLAGS) -o $@

$(OUT)/obj%.c.o: %.c
	@mkdir -p $(dir $@)
	$(CC) $(CFLAGS) -c $< -o $@

$(OUT)/obj%.s.o: %.s
	@mkdir -p $(dir $@)
	$(CC) $(ASFLAGS) -c $< -o $@
