CC = x86_64-w64-mingw32-gcc
CFLAGS = -std=c11 -O2 -Wall -Wextra -Werror -I$(BOOT) -MMD
OUT = target/win-xp2
.DEFAULT_GOAL := $(OUT)/host.exe
BOOT = ../c6-re/native/bootstrap
SOURCES = $(BOOT)/context_host.c $(wildcard $(BOOT)/*/*.c)
OBJS = $(patsubst $(BOOT)/%.c,$(OUT)/%.o,$(filter-out %/probe.c %_probe.c $(BOOT)/configuration/%,$(SOURCES))) $(OUT)/save/save_probe.o $(OUT)/trace.o

# MinGW ships the x64 zlib runtime. Link its exports directly.
$(OUT)/zlib1.dll:
	mkdir -p $(@D)
	cp "$$($(CC) -print-file-name=zlib1.dll)" $@

$(OUT)/host.exe: $(OBJS) $(OUT)/zlib1.dll
	$(CC) -municode -static -Wl,--image-base,0x150000000,--wrap=bootstrap_save_probe -o $@ $^ -lbcrypt

$(OUT)/%.o: $(BOOT)/%.c
	mkdir -p $(@D)
	$(CC) $(CFLAGS) -c -o $@ $<

$(OUT)/trace.o: scripts/native/windows/trace.c
	mkdir -p $(@D)
	$(CC) $(CFLAGS) -c -o $@ $<

-include $(OBJS:.o=.d)

$(OUT)/job-manager/job_manager.o: CFLAGS += -DEXP_JobManager_SpawnList=bootstrap_empty_spawn
$(OUT)/job-manager/job_manager.o: scripts/native/windows/Makefile
