# CLAUDE.md — Nuclear Strike in Rust

Hand-over for future sessions. What is done and what is open: **PLAN.md** (keep it current).

## Goal (the user's)

A native port of Nuclear Strike (EA, 1997, PC version of the PlayStation game, with 3Dfx Glide
support) in Rust, in the style of `C:\!Code2\future_rust_cop` (Future Cop: L.A.P.D.): the
game's own EXE recompiled with Cranelift, Windows/DirectX/Glide/Miles implemented in Rust,
Glide drawn with OpenGL. The original hardly runs on modern Windows.

Only code is ever shared; players supply their own game files. **Never commit anything
derived from the EXE or the CD** (translated code, extracted data). `game_files/` and CD
images are git-ignored.

## The user

- New to reverse engineering; explain in plain words, give a recommendation, not a survey.
- Speaks German; works in short sessions and watches usage limits.
- Confirm before anything outward-facing or destructive (pushing, deleting).
- Prefers clean Rust over generated C; performance comes later.
- Never add Co-Authored-By or other AI attribution to commits.
- The game's functions that produce faults may be replaced by new code (recomp_kit rule):
  no complex work-arounds to keep a faulty original.
- The user tests; on "commit und push" do it at once. Keep own test runs to a minimum.

## Relation to future_rust_cop

Decided 2026-11-07: shared code is **copied** from future_rust_cop and adapted (no shared
crate). When porting more of it (platform layer: user32, gdi32, ddraw, dinput, dsound,
window, gl, glide), copy the file, strip Future Cop's hooks and addresses, and keep its
design. Its CLAUDE.md explains each copied module in detail.

Copied so far: `rt.rs`, `lift.rs`, `lift/x87.rs`, `jit.rs`, `discover.rs`, `smc.rs`,
`image.rs`, `iso.rs`, `platform/mod.rs` (core only), `kernel32`, `advapi32`, `user32`,
`gdi32`, `ddraw`, `dsound`, `misc`, `window`, `gl`, `examples/dis.rs`, `tests/` (x87, smc).
Left out: FCop's dialogs (`dialog/`), gamepads, cheats, recording, display settings.

Recompiler core from recomp_kit (2026-12-13, its `crates/recomp/src` as of f1fcfaa, copied
whole: `lift.rs`, `lift/x87.rs`, `lift/mmx.rs`, `rt.rs`, `jit.rs`, `discover.rs`, `smc.rs`,
`image.rs`, `ver.rs`, and its `tests/`). Brings: small functions inlined at direct calls,
rep movs/stos forward as loops, flag liveness, x87 control and status word in variables, TOP
read once per cached run, versions for 0x07f and the usual control words, 0xe3f inline, the
x87 cache written back before falling into the next function, overlapping instructions as
joins, MMX. Our changes to it: `config.rs` reads `NSTRIKE_<NAME>` (the kit reads command-line
options); `image::set_publics` (CodeView names, over `data/symbols.txt`); Watcom data sections
reach up to the next section (DGROUP is used up to 0x500000, beyond its raw size);
`Program::build` takes code immediates (`push offset callback`) as entries, also in functions
found on the way (Miles timer callback 0x497d3c, ObjMgr's draw callback 0x42c018);
`TEXT_START`/`TEXT_END` and `data_after_text` (BEGTEXT's DirectInput formats as data) in
`lib.rs`. `NSTRIKE_WATCH` no longer names the last loop head (the kit's `rt_yield` has no
address). Not taken: PowerVR, launcher, gilrs-core/DualSense, CD music, switches as
arguments, semaphores/thread messages/ToAscii (the game uses none).

## The game

- CD (`Nuclear Strike (USA).bin`, Mode1/2352, volume `NUKEPC`): `setup.esa` (EA installer
  archive: NUKEPC.EXE, MSS32.DLL, MEMVXD.VXD and the `data` folder), `worlds/` (7 levels:
  .bin .bnt .hmp .pal .res .sap .snd .tpc), `video/videos.res` (355 MB), `Glide/`, `directx/`.
- `NUKEPC.EXE` (US, 1 134 940 bytes, SHA-256 `af308478...26daad`): built with **Watcom C**
  (sections BEGTEXT 0x410000, DGROUP 0x4d0000, .bss 0x500000; all virtual sizes 0: `image.rs`
  takes up to the next section). Entry `_wstart2_` 0x4a841e. Watcom's register calling
  convention (eax, edx, ebx, ecx; names end in `_`): matters for our hooks only.
- It carries **CodeView 5 debug info (NB11)** at the end of the file: 2164 named code addresses,
  ~940 data names. `src/cv.rs` reads the publics; they give discovery its function ranges
  (no Ghidra export needed) and `image::symbols()` its names. `data/symbols.txt` is only for
  what has no name there.
- Imports: kernel32, user32, advapi32, winmm (timeGetTime), DirectDraw, DirectInput,
  DirectSound, **Miles Sound System** (`mss32.dll`, 36 `_AIL_*@n` functions: samples, MIDI
  out, timers; music is the game's own sequencer sending MIDI, `AUD_IMS1.SF2` a SoundFont),
  `DeviceIoControl` on `\\.\MEMVXD.VXD` (a Win95 driver: to be faked). Glide 2.x is loaded
  with LoadLibraryA("glide2x.dll") + GetProcAddress of `_grX@n` names, as in Future Cop.
- Install layout (FINSTALL.SSF): NUKEPC.EXE in the folder, groups STRIKE_FILES -> data,
  STRIKE_HUD/SMFD/FONTS/FE/MSGBOX -> data\Hud, SMFD, Fonts, FrontEnd, MsgBox; FULL_SAV_FILE
  (nukepc.sav) -> data; CD worlds -> data\Worlds. Videos stay on the CD (game: `gRootCD`).

## How it works (new here; see future_rust_cop's CLAUDE.md for the copied modules)

- `src/esa.rs`: EA archive entries (name, group, size, method PKWA/NULL, stored size,
  offset) and `explode` (PKWARE DCL, after zlib's blast.c).
- `src/setup.rs`: `game_files/NUKEPC/` (next to nstrike.exe, else in the current folder);
  installs it from a CD image (in game_files, next to nstrike.exe, or the current folder) as
  the installer would, plus `video/`; checks the EXE's SHA-256.
- `src/cv.rs`: CodeView publics; `functions()` = ranges from one public to the next in
  BEGTEXT (the DirectInput data formats `_c_dfDI*` at its end are data).
- `discover.rs`: TEXT 0x410000..0x4c0f58; data pointers scanned in DGROUP at **2-byte
  steps** (Watcom's XI/YI start-up tables have 6-byte entries).
- `lift.rs`: segment registers in mov/push/pop read as flat selectors (CS 0x1b, FS 0x3b,
  GS 0, else 0x23), writes are dropped (Watcom's start-up, `push ds; pop es`).
- Division by zero does not stop the game: the event handler logs it once per address and the
  division goes on by 1 (the PlayStation's does not trap; matRotTransPers_ 0x413e16 divides
  by a point's depth, exactly 0 at times: a crash seen 2026-11-07). The default `rt` handler
  (tests) still dies.
- `discover.rs` also takes 32-bit immediates pointing at not yet decoded code as entries
  (`push offset thread_proc`), and `jmp cs:[reg + table]` (reg = index*4) as jump tables.
- `image.rs`: a section with raw offset 0 (Watcom's .bss) is uninitialised: zeros.
- `platform/mod.rs`: the game sees itself at `C:\NUKEPC\NUKEPC.EXE` (the command line too:
  it takes its folder from it) and the CD as D: (`D:\worlds` = `data\Worlds`);
  SetCurrentDirectoryA is followed (`guest_parts`). HOOKS: SelectorFromLinearAddress_,
  gl_CopyBitmap_ (`glide.rs`).
- `kernel32.rs`: VirtualAlloc is 64 KB aligned (Windows' granularity): the game's memory
  manager SSMem (0x440dd0...) breaks its free list otherwise (SSMemAllocAlign's padding).
  DeviceIoControl (MEMVXD) fails. Sleep(0) sleeps 1 ms when another
  guest thread runs: guest threads take turns (`turn_take`), and WinMain's PeekMessage/Sleep(0)
  loop otherwise took the turn back at every loop head of the game thread. It also sleeps in a
  thread below normal priority (WinMain's, LOWEST): it yielded at once while the game thread
  was in host code, took the turn ~340 000 times a second and kept a core busy; the game
  thread was ~10% slower (2026-11-08). The frame rate still swings in phases of seconds with
  the same work: the game thread runs on whichever logical CPU Windows picks, and is slower on
  a core's second hyperthread beside other processes (pinned to one core: ~425 instead of
  ~375 fps, still swinging; not done).
- Guest threads (`platform::GuestThread`, 2026-11-08): SuspendThread/ResumeThread (and
  CREATE_SUSPENDED) stop a thread at its next loop head or before guest code after an import
  (never in host code: it holds none of our locks). The turn goes to waiters by
  SetThreadPriority's priority: a holder yields at once at a loop head when a higher one waits,
  else after `SLICE`, then politely (behind all waiters: no starvation). The game: WinMain's
  thread LOWEST, the mission text, `virtual_timer` and a Miles timer callback HIGHEST, the CPU
  speed test TIME_CRITICAL. Losing the window's focus sends WM_ACTIVATEAPP 0 (`user32`, not in
  scripted runs): in a mission the game pauses (HUDPauseGame_, P resumes) and suspends its game
  thread (WindowProc 0x4a13f8; not at the first deactivation: its flag `[0x4eee88]` starts at
  1); WM_ACTIVATEAPP 1 resumes it. Its ShowWindow(SW_MINIMIZE) is ignored.
- `dinput.rs` (new): system keyboard (DIK codes from `user32::poll`) and mouse (raw motion
  from winit's DeviceEvent), GetDeviceState and buffered GetDeviceData. `NSTRIKE_DI_LOG=1`.
  The keys a gamepad presses (`pad_keys`) are held in the keyboard's state too (no joystick
  device: a DirectInput joystick knew X/Y and buttons only, used with the game's check box).
- `gamepad.rs` (new, 2026-11-22, as future_rust_cop's): gilrs (started in main.rs before
  compiling, polled in `window::pump`), first pad; bindings in `game_files/gamepad.toml`
  (`action = controls`, any button, trigger, D-pad, stick direction; written with the
  defaults at the first start; modern twin-stick defaults). The game's controller: a thread
  reads the devices every 5 ms into a record, Controller_ProcessInput_ 0x446a6c runs the
  attached contexts' criteria (list at controller [0x51e408] +0xf5, newest first; mission
  [0x51e3f0]/[0x51e3f4], global [0x51e3e0], front end [0x51e3e4], message box [0x51e404])
  into state variables (i16 value, i16 full scale, ...) and commands. Digital actions press
  the key of the game's keyboard binding for the command (table [0x4e8608], 11-byte entries
  u16 command, u16 key; commands: 8 chain gun Space, 7 Hydra X, 9 Hellfire Z, 0xa wingtip C,
  0x10 set target LShift, 0x12 cargo D, 0x2c SMFD Enter, 0x17 HUD H, 0x16 camera NumEnter,
  0x1a radar zoom RShift, 0x1b pause P, 0x15 Esc): the game's own edges and repeats. Movement
  is analog: Controller_ProcessInput_ hooked, after it our amount * 255 goes into the state
  variables where larger (forward 0x51e43c, reverse 0x51e454, turn 0x51e46c / 0x51e434, jink
  0x51e45c / 0x51e464; +2 full scale 255): the chopper's motion 0x41da50 scales by them.
  Outside flying (newest context but the global one not the mission's) fixed menu keys:
  D-pad / left stick arrows, A Enter, B / Start Esc, X Tab. Our menu's Gamepad page binds
  (`menu.rs` Row::Bind: Enter / A waits for a pad control, which is added or removed and taken
  from other actions, Delete / X unbinds, "Default bindings"); while our menu is open the pad
  holds no game key and its presses come as `window::Input::Pad` (arrows, A, B / Start).
  `NSTRIKE_PAD_LOG=1`.
- `miles.rs` (new): AIL_* on the dsound mixer (`dsound::Sample`: linear gain, signed 8-bit,
  loop counts; double buffering through `dsound::sample_queue`: speech, waited for); the driver's +0x4c is an IDirectSound (the movie player uses it); timers
  are threads calling `callback(user)`. MIDI (`midi.rs`, 2026-11-08): the game's sequencer
  (timer callback 0x497d3c, 60 Hz) sends GM channel voice messages; they play on rustysynth
  with `data\AUD_IMS1.SF2` (19 presets: exactly the programs the music uses, drums bank 128),
  queued and applied at the output's next block, mixed in `dsound`'s output callback;
  AIL_set_sequence_volume ramps the gain (`NSTRIKE_MIDI_LOG=1` logs the messages).
  Without Miles the game stops: "Unable to initialize audio system". `NSTRIKE_AIL_LOG=1`.
- `dsound.rs`: the primary buffer reports 64 KB (the movie player sizes its buffer by it).
- `frames.rs` (new): the game's clock (sysUpdateTick_ 0x4823d0 hooked, µs). In a mission the
  logic runs 60 frames a second whatever the display (2026-11-07): much of it counts frames,
  not time (above 60 fps explosions never ended, missiles left a trail piece a frame, the
  hook's pick-up took the controls for good). The mission loop 0x46be9c waits at the start
  of each frame (its sysUpdateTick_ calls, return 0x46bfc8 / 0x46c2f1) until it is due; its
  clock goes on by exactly 1/60 s (`logic_frame_us`). Menus: paced at grBufferSwap
  (display's refresh rate or `frame_rate`). `NSTRIKE_FPS=1` logs frames a second.
- `pictures.rs` (new): pictures between logic frames, as
  future_rust_cop's `fps.rs`. Each picture shows the game a frame late, interpolated between
  the last two logic frames: the camera (StrkCam_Update_ hooked: position [0x503f54], angles
  [0x503f64]; the matrices made with Camera_SetYPR_, the sun with Actor3D_UpdateSun_) is
  swapped in only while drawing (Rndr_TerrainRender_, ObjMgr's draw callback 0x42c018,
  Actor3D_DrawDeathDot_, HUDUserDraw_ hooked); an object (+0x2c position, +0x38 matrix 3x3
  i16; children [+8], next [+0xc]) only while 0x42c018 draws it. ObjMgr_ProcessAllObj_: per
  visible tile 0x42c000 moves (Obj_Process_), 0x42c018 draws. In the wait before the next
  logic frame the loop's drawing runs alone (`picture`: disp_FrameChange_ with the loop's
  argument, terrain, the visible tiles' and the high-rate list's objects, HUD,
  Order_DrawOT_); afterwards the static data (0x4d0000..0x56c200) and the drawn objects'
  memory are put back; an object's matrix turns by quaternion between the two frames, its
  columns' lengths (the game's matrices are rotations scaled along the model's axes, 0.97..1.03)
  interpolated apart (2026-11-12: as a rotation, objects turning drew 1-2% smaller between
  frames; rows made 1 long turned them a little); a picture draws an object from the place
  noted at its frame's first drawing (the boat's draw turns its own matrix: drawn from memory
  again, at the newest frame, it turned twice; left, the game's own: the start boat's matrix
  grows 1.021 -> 1.032 rocking and jumps back every ~5 s, ~1% smaller at one angle; its writer
  not found yet) (not SSMem's heap lists 0x4e8454.., 0x51d990..: their records live
  elsewhere, putting them back broke the heap); the terrain draws from its data as before the
  frame's own drawing. While a picture draws, the game thread keeps the turn (`hold_turn`:
  the audio timer's changes were undone, sounds went missing). `NSTRIKE_FPS=1` also logs
  pictures a second and their swap/draw times. A picture is drawn only when the swap it
  will be shown at (the one after the pending one: `next_shown() + picture_period()`) comes
  before the next logic frame is due; else that logic frame runs at once (up to a period
  early, its clock unchanged). Before (2026-11-08), such pictures were clamped to the newest
  frame: steps of 0.69 / 0.31 frame alternating at 120 Hz, moving things looked doubled.
  The camera of a picture is not made with Camera_SetYPR_: StrkCam_Update_ keeps its angles
  in 16.16 (`[0x52301c]`..), but builds the camera from whole 1/4096 turns, which step
  unevenly in a turn (7, 8, 6, 8 a frame) and swing the camera's place (back by `[0x523030]`
  along the matrix's third column, aside by `[0x523068]`): the picture shook in turns
  (2026-11-08). Per logic frame the point followed is noted (`base`: the camera less that
  offset, with the game's own matrix); a picture interpolates the fine angles, builds the
  matrix in floats (`rot_yxz` = BuildRotMatrixYXZ_) and places the camera from `base`.
  A present thread of ours shows the game's pictures (`window::present_later`, 2026-11-11):
  `show_texture` on the game thread sets a fence and hands the picture over (waiting only
  while the one before is still being shown); the present thread (priority HIGHEST, its own
  shared context) waits for the fence on the GPU and runs `gl::Shared::present` (blit and
  swap; `gl::PAINT` keeps the window's thread from drawing at the same time, `window::LOOK`
  carries overlay, video and window size over). The buffers trade places at grBufferSwap, so
  the game draws into the other one meanwhile; `glide`'s resize and grSstWinClose wait
  (`present_wait`) before they make anew or delete them. The game thread swapped itself
  before: SwapBuffers took 0.4 to 0.7 ms of its time in the driver (also with all effects
  off), ~15% at 200 fps (mission 1 ~202 -> ~243 fps). The window's thread showed them at its
  next turn before that: 1.2 to 7 ms apart at
  240 fps while their contents were 4.2 ms apart (the helicopter shook against the ground).
  `pace` sleeps up to 1.5 ms before the due time and spins the rest (now 4.0 to 4.4 ms).
  With the setting `vsync` (F10, `NSTRIKE_VSYNC`) the shared context swaps with interval 1
  (`frames::vsync`, set in `Shared::present` when it changes); the pace stays ours (the driver
  queues pictures while the game is slower than the display: the swap returns at once).
- The chopper's autopilot (flynVehiIntrBehavior_ 0x4251dc, the hook pick-up flies it over the
  load) steps by time / 0x114 with the rest dropped: at 60 frames (256) no step ever, the
  controls stayed taken. `frames::autopilot` carries the rest. `NSTRIKE_CTRL_LOG=1` logs
  controller contexts, the hook's states (0x41ec8c) and the player's pick-up fields.
- A test run into the first mission: `NSTRIKE_INPUT="500:focus 4000:Enter 7000:Enter
  10000:Enter 25000:Enter 30000:Enter 35000:Enter"` (key names are case-sensitive: `Enter`,
  `Up`, `Left`; unknown ones are logged), flying from ~45 s.
- Profile 2026-11-11 (mission 1 flying, all effects, ~180 fps): guest code only ~30% of the
  game thread, our Rust ~40%, GL driver calls ~26%. Fixed then (~179 -> ~193 fps): the glFlush
  above; the per-primitive tags (who made it, ring, object, HUD) one map `wide::TAGS` (four
  SipHash sets/maps before); `ao` inserts a projection's points under one borrow and
  `depth_near` searches a flat grid. Then (~190 -> ~198 fps): `pictures::ranges_read` copied
  the terrain's ~54 KB byte by byte through a flat_map iterator, and the 625 KB static data
  buffer of a picture is reused (`KEPT`: a new one each time came fresh from the system);
  pictures' own work ~8% -> ~2%. Then (2026-11-11, ~175 -> ~205 fps, guest share 30% ->
  37%): the game marks a texture page's rows (vramSetDirty_) and gl_TransferTextures_
  downloads them a row at a time, every picture (~30 000 rows a second, the picture's
  restore of the static data marks them again): rows equal to the kept raw texels are
  skipped (~87%), the others staged (`Texture::stage`) and uploaded together when the texture
  is next drawn with (`Glide::refresh` -> `commit`, a flush first); per-call costs: the
  thread's id cached (`glide::thread_id`), the thunks per thread (`on_event`'s `KNOWN`, no
  THUNKS lock), `turn_yield` without Arc clone and mutex; loop heads stop calling
  `rt_yield` while the holder's slice lasts or a picture holds the turn (POLL cleared;
  waiters wait with a timeout of SLICE/2 and set it again: 4.5 million calls a second ->
  2000); `ao::tune` reads the environment once (it was read per smoke primitive); the
  picture's static data is kept up to date and put back by the pages written (guest memory
  reserved with MEM_WRITE_WATCH, `Memory::written`). `NSTRIKE_FPS` also logs draws, uploads
  and unchanged rows a second. AVX: Cranelift already compiles the guest for the host's
  features (`cranelift_native`); our Rust built with `target-cpu=x86-64-v3` was not faster
  (A/B 2026-11-11). Samples of `_bezBezierParameterize` are the hooked terrain projection
  0x4b96c0 after it (6%: a native version would be ~5%); 0x475314 / 0x475a34 (~9%) are
  gl_RenderPoly_'s renderers of poly types 8 and 9. Tried (2026-11-11, no gain, not kept): the 0xc7f
  versions over single-entry regions with forward branches (their clamps fcomp, fnstsw,
  sahf, jae cut the straight runs short): the renderers' cost is their size (~50 KB of
  machine code each, the memory base spilled and reloaded at every access), not the rounding.
  Then (2026-11-11, ~249 -> ~276 fps): the guest memory is reserved at `rt::FIXED_BASE`
  0x7fff0000 (below 2 GB, above the shared user data page) by `platform::reserve_memory`
  before compiling; the lifter takes the base as a constant (`lift::FIXED_BASE`, in the
  cache key), folded into each access's displacement: no register, no reload from the stack.
  If the place is taken, the base is read from `Cpu::mem` as before (logged); the tests
  reserve memory per guest and keep that path.
  Then (2026-11-12, ~276 -> ~294 fps): the two projections (0x4b96c0 terrain, 0x4b98c2
  models; ~11% of the game thread lifted) run in Rust (`projection.rs`, from `ao`'s hooks):
  the same operations in the same order, the SSE rounding truncating for the whole list and
  each result cut to 24 bits (as `arith_rz`), the original's quirks kept (the model's last
  point not in its "any on screen", its edx). `NSTRIKE_PROJ_CHECK=1` runs both and logs
  differences (none in ~940 000 lists of mission 1). Samples named `_bezBezierParameterize`
  were these. Left: GL driver ~20% (flush ~8%: data
  2%, draw 2%, state), `Glide::add` with the depth lookup ~12%. Our own code
  symbolised: `cargo rustc --release --bin nstrike -- -C link-arg=/MAP:<file>` (own target
  dir) and `NSTRIKE_SAMPLE_RAW`.
  Then (2026-11-12, ~316 -> ~381 fps): gl_RenderPoly_'s renderers of poly types 8 and 9
  (0x475314 grey quad, 0x475a34 shaded quad; ~15% of the game thread, ~500 000 quads a
  second) run in Rust (`render.rs`): the corners into the Glide layer's GrVertex at 0x523550
  as the FPU computes them (these run under 0x27f, not 0xc7f: a double's operation, the
  store rounding to nearest; 0xc7f done too), the layer's state setters (0x472590...) with
  their variables in guest memory (`[0x4ede64]`.., the other renderers use them), their
  Glide calls under one lock (`glide::run`, `glide::Call`). A page not yet downloaded runs the
  original. `NSTRIKE_RENDER_CHECK=1` runs both and compares vertices and variables (none
  differ in ~6 million quads). Type 4 (0x473c4c, the same as a triangle; ~1.2 million checked, none differ) since then too; its grAADrawTriangle is our grDrawTriangle. Order_AddPolyToOT_ (~3%) is an insertion into a sorted list: its cost is walking the list, not worth a hook.
  Then (2026-11-12, ~381 -> ~400-410 fps; runs of the same build differ by about 20 fps): our own
  code profiled (`NSTRIKE_SAMPLE_RAW` against a link map): `ao::depth_near` compared squared
  distances (hypot was most of it), `Glide::cast` no longer collects a Vec per primitive, a
  vertex goes into the batch in one copy, a texture is looked up once per primitive,
  `rt_hook` gets the hook's index (in address order) from the stub instead of a binary search
  (~2 million hooked calls a second), the projected points are an open-addressing table
  (`ao::Points`; ~6400 a picture). Left of ours: `Glide::add` ~12%, the depth lookup ~8%,
  `projection::compute` ~6%, `wide`'s tags ~4%.
  Then (2026-11-12, all effects on, A/B ~660 -> ~680-695 fps at 1600x900): `wide`'s tags are a
  table per 64 KB block indexed by the address (`wide::Tags`, no hashing), `ao::depths` takes
  a short path when every vertex has one z, and `render.rs`'s quads go to `Glide::add` as one
  `glide::Call::Quad` (corners, depth and state once for both triangles; the depth's
  reference, the depth buffer's fill and the s, t box are the quad's, not each triangle's).
  Then (2026-11-13, A/B ~468 -> ~488 fps): `ao::Points` takes the hash's top bits (bits 8..
  of the product depend on x and y's low 7 bits only: points 16 pixels apart in y shared a
  slot), the lookup rounds inline (round() was a call), `Glide::add` reads each corner once
  (s, t with the division were read twice, x, y up to three times) and divides only when oow
  is not 1, `depth_near` searches the 2 x 2 cells its reach touches (not 3 x 3). Left of ours,
  spread thin: `Glide::add` ~9% (guest memory reads of the GrVertex), the lookup ~4% (the
  table's loads), `depth_near` ~2.5%, `ao::point` ~2.5%. Profiling: llvm-objdump and
  llvm-symbolizer are in `C:\Program Files\LLVM\bin`; the raw samples (only the last 2 s)
  against the link map give a function's hot offsets. A/B: runs of one build differ by the
  intro's skip (the mission starts seconds apart): compare from the mission's start.
- Speed (mission ~330 -> ~415 fps unlimited, 2026-11-07): the renderer runs x87 with control
  word 0xc7f (24 bits, truncating). `lift/x87.rs` `round24` rounds those results inline (the
  double result cut to 24 bits; when it lies right on a 24-bit number or a middle, the error's
  sign from TwoSum/fma decides); only other modes, subnormals and infinities call
  `rt_fpu_round` (it took 24% of the game thread). `tests/x87.rs` `x87_precision` checks it
  against `rt_fpu_round`. The common cases (`round24_between`, 2026-11-08, ~300 -> ~350 fps):
  s between two 24-bit numbers, or on one with no error (exact: the error from TwoSum/fma is
  only a branch's condition), or an exact zero; the game's results are often exact (~20
  million a second went to the slow `round24`, its branch mispredicted). The cut is done in a
  vector register (`vpaddq`/`vpand`, not via an integer register: the next operation waits
  for it); the mode's values are stored once a run into `Cpu::x87_mode` (nobody reads them:
  without a use in a dominating block Cranelift made them again in every operation's block).
  `tests/x87_bench.rs` (ignored; `--ignored --nocapture`) times a projection-like loop per
  point under 0xc7f and 0x27f. Straight runs with at least 4 x87 operations (`rz_runs`) are
  lifted twice (`versions`, 2026-11-08, projection 16.6% -> 7.1%, bench 71 -> 42 ns): if
  the control word says 24 bits truncating, `rt_mxcsr_rz` sets the SSE rounding to truncate
  and each operation is the double one cut to 24 bits (truncating twice is truncating once),
  tested only for a normal result (`arith_rz`), a float store is fdemote; `x87_settle` puts
  MXCSR back at the run's end. The cache is written back before the run (no value computed
  before the switch is shared into it); results are branch conditions (made after the
  switch). `rt_fpu_round` runs with the default rounding itself. Not in such runs: fldcw,
  helpers, fild qword. A float store beyond a float's range under 0xc7f gives the largest
  float (the FPU's masked overflow), not infinity (`rt_fpu_round` gave infinity before). `rt_lookup` (indirect calls) reads a dense table over the code;
  thunk addresses miss at once. Glide imports that never wait keep the turn (`SLOW_GLIDE`
  lists those that give it up). A thread keeps the turn at loop heads for `SLICE` (0.5 ms,
  `tsc`): the game and controller threads traded it 60 000 times a second.
  `NSTRIKE_SAMPLE=1` (`sample.rs`): a sampling profiler of the game thread (function or host
  module, every 2 s; with `NSTRIKE_DUMP=<addr>` that function by offset in its machine code, as
  the dump shows it; `NSTRIKE_SAMPLE_RAW=<file>` all samples, our own code as `nstrike.exe+off`:
  symbolise with a build with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` and
  llvm-symbolizer; in system code the stack is unwound to our frame (40 frames, a module's run named once): "ntdll <- nvoglv64 <-
  nstrike.exe+off").
- x87 registers cached (2026-11-07, ~415 -> ~520 fps with the next item; outdated: 2026-11-08
  ~240-280 fps, CPU-bound as always): `lift/x87.rs`
  `Cache` keeps ST(i) as Cranelift values along straight runs of instructions (by place
  relative to TOP at the run's start), with the control word and its rounding tests (`Mode`);
  written back by `x87_settle` before join points (`Lifter::joins`: branch targets), anything
  not a plain integer instruction, helpers. Off in functions with jump tables or rewritten
  instructions. fild/fistp qword's exact integer stays in memory, not moved by fxch.
  `tests/x87_cache.rs` runs random x87 chains cached and uncached (`lift::X87_CACHE`) and
  compares. glGetUniformLocation in `Glide::copy` (a frame's MSAA copy) cost 11%: NVIDIA's
  lookup makes system calls; `gl::uniform` caches. `NSTRIKE_DUMP=<hex addr>` disassembles a
  function's compiled code (the cache file is not read). Left: guest code ~68% of the game
  thread, the projection routines (vec3fp16_Project*ListASM_) ~25%.
- `rt_yield(cpu, loop head)`: `NSTRIKE_WATCH=` logs the last loop head a spinning thread
  yielded at, `NSTRIKE_WATCH=568b14,...` also dwords of guest memory, every 2 s.
- Fault reports name the nearest compiled function below the host address, hooked functions'
  recompiled originals included ("(the hooked function's original)"; before 2026-11-30 a
  fault in one named the function before it, often SelectorFromLinearAddress_).
- Debugging that worked: hooks logging the game's own functions (SSMemAlloc_ ...), and
  write-protecting a guest page (VirtualProtect on `mem().base + a`) to catch the writer.
- `glide.rs`: future_rust_cop's version d1f9ad0 (before its effects, widescreen, hooks);
  4:3 at the window's height. The game draws Glide on its game thread, not the window's:
  `window::with_gl` gives such a thread a context sharing the window's (`gl::Gl::share`,
  made by the window thread at its next pump; the window's surface is shared by pointer);
  `show_texture` from there hands the texture over with a fence (`SHOW`). The game draws from
  two threads (the game's, and `trantext` for the text before and after a mission): Glide's
  state is global (`GLIDE` mutex); what contexts do not share (framebuffers, VAOs) is made
  per thread (`Local`), and while another thread drew within the last two buffer swaps every call
  ends with glFlush (swaps and clears always do; `drawers`. Before 2026-11-11 by the count of
  `Local`s: the mission text's thread keeps its own after it ends, every call in a mission
  flushed). The alpha
  test is a vertex attribute (the game changes it between almost all primitives: one draw
  each, 2026-11-08); a batch ends only at a change of chroma key, filter, clamp, clip. A
  change of the blending alone starts a part of the batch (`parts`, recomp_kit 768926c,
  2026-12-13): one upload, the parts drawn one after the other, `blend_part` sets per part
  what hangs on the blending (edge, depth attachment's gmode, depth writes and bias), the
  shadow casters taken per part (`add_casters`). `NSTRIKE_FPS`'s draws count the parts. The TMU's
  memory (texture arrays, textures, palette) outlives grSstWinClose (`KEPT`), as on the card.
  `NSTRIKE_SHOT_MS` sets the picture interval of NSTRIKE_SHOT. The game's Glide
  layer is `gl_*` (0x478cc8...): `gl_ScaledTransferToLFB_` draws 16-bit pictures (movies,
  menu backgrounds) as 128x128 tiles, `gl_CopyBitmap_` saves what is under the cursor with
  grLfbReadRegion (hooked: the save is kept on the GPU and drawn back from there, flags 7 save,
  6 restore, 0xa the cursor itself) over rectangles rounded outwards (`target_rect_out`: at 1080 high, scale
  2.25, an edge on a pixel's middle left cursor lines behind), `gl_SetTMUPaletteRange_` the palette. `NSTRIKE_GLIDE_LOG=1` logs downloads.
- `src/settings.rs` (new): the port's settings in `game_files/nstrike.toml` (`key = value`,
  written whole with comments at the first start and on every change: `update`); wrong values
  keep the default and are reported. `get()` = the file with `NSTRIKE_WINDOW`,
  `NSTRIKE_FULLSCREEN`, `NSTRIKE_FRAMERATE`, `NSTRIKE_VSYNC`, `NSTRIKE_MSAA`, `NSTRIKE_FILTER`,
  `NSTRIKE_WIDESCREEN` over it (not saved). The game's own settings stay in its Config menu / nukepc.sav; the game's menu is
  not extended, except for what it has (resolution).
- `src/platform/text.rs` (new): the text before and after a mission is written letter by
  letter by its own thread (0x49d4d8, `trantextDisplay_`), paced by `clock_` (1/100 s: a
  picture and a letter every 10 ticks, 30 after a line; between them `Sleep(ticks * 10)`).
  Written 4 times as fast (`SPEED`, not a setting): in that thread (hooked, thread-local
  flag) `clock_` (0x4a5c7e, hooked) runs 4 times as fast and `Sleep` is 4 times shorter
  (kernel32 `sleep`). Mission 1's text: 8.4 s originally, 3.4 s at 3x.
- `src/platform/menu.rs` (new): our menu on F10 alone (VK 0x79, not passed to the game),
  pages behind tabs as recomp_kit's `options.rs` (2026-11-28): Display, Effects, Lighting, Gamepad;
  Tab / PgUp / PgDn / LB / RB or a click on a tab turn the page, a long page scrolls in small
  text, it opens at the page shown last. Drawn into
  the window's overlay (640x480 ARGB, over the picture's 4:3 middle; font `font.rs` from
  future_rust_cop). `window.rs` owns the `Menu` while open: `App::push` hands it all input
  (mouse moves converted to overlay pixels), the game gets only keys/buttons going up, focus
  and close; raw mouse motion is held back, the cursor shown and released. Changes apply at
  once (`frames::set_rate`, `glide::set_msaa/set_filtering`, fullscreen and window size by
  the window) and are saved. While open, the mission loop waits in `logic_frame_us`
  (`menu::wait_closed`, drawing pictures so changes show); afterwards the logic clock goes
  on with the guest's (whole ticks) and the mission start `[0x4ed728]` and last tick
  `[0x54d920]` move by the pause too, as strikeClockPause_ does. (Before, the logic clock
  lagged the guest's: the game's Esc menu set the mission start from the guest clock, the
  mission time went back, Slerp_ 0x413f40 looped ~4 billion times: frozen.) Menus outside missions keep running. `NSTRIKE_INPUT` items go through it too
  (`50000:F10 52000:Down 53000:Right`).
- `src/platform/wide.rs` (new, as future_rust_cop's): widescreen (Hor+) in missions. The
  projection's x scale `[0x568af0]` (View_SetWindow_ 0x48d7d0 makes it, with the clip margin
  `[0x568af8]` and bound `[0x568b00]`) is narrowed by k = (4/3) / aspect before every logic
  frame and picture; the Glide target takes the window's aspect and the 3D picture is
  stretched over it. The HUD shares the 3D picture's ordering table (its own window only in
  some HUD modes): primitives made in HUDUserDraw_ (disp_AllocPoly_ hooked) or under another
  window (message boxes) are drawn in the 4:3 middle (gl_RenderPoly_ hooked, `glide::View`);
  while the HUD runs the x scale is the 4:3 one. The terrain trapezoid (ViewPort_Init_
  0x46f368, corners in tiles) is widened by 1/k; its tile count sizes TileMgr's lists at the
  mission's start, so it is made for at least 16:9. The visible tiles come from
  0x467b04: 0x4672bc writes the trapezoid's rows into a stack buffer (`[ebp-168h]`, 64 rows),
  0x4676d4 reads them; the wide trapezoid, turned, has more and overwrote the saved ebp
  (streaks of missing terrain flying forward and turning, then crashes): both hooked onto a
  buffer of ours (2026-11-08). The mission menu (R, SMFD_Enter_/SMFD_Exit_ hooked) is 4:3 from its
  start: it draws its frame once, and the target, still wide for the HUD's last 250 ms, turned
  4:3 afterwards, made anew black (`glide::follow_window` at SMFD_Enter_). The cockpit HUD
  modes (1 and 2; H cycles 0, 1, 2, off) are 4:3 as well (HUDUserModeSet_ 0x45f2b4 hooked).
  The game allows them only at 640x480: both checks are patched out (`wide::PATCHES`, applied
  to the image before compiling by `Image::patch`, which checks the old bytes); the panel is
  placed and scaled by the screen's size already. HUDUserDraw_ draws the whole panel only when
  `[0x51f1b9]` says so, else the changing parts: when the Glide target is made anew (4:3,
  window size, MSAA) `wide::redraw` sets it for the next two HUD frames.
  A message box (the Esc menu's, every frame) saves the window set with View_GetWindow_ (a
  new copy), draws under window 0 and sets the copy back: copies of a 3D window count as 3D
  (`COPIES`, View_GetWindow_/View_FreeWindow_ hooked; before, the 3D picture was stretched
  4:3 from the first Esc on, 2026-11-10).
  The HUD places nothing from 3D positions; 3D sprites size by the x scale. Wide only while the HUD is drawn (else
  4:3). Setting `widescreen` (F10 Display page), `NSTRIKE_WIDE=<aspect>` forces one (0 off).
  `window::window_size` from other threads reads the size of the window's last drawing (it
  was 1280x960 there: the Glide target was always 960 high).
- `src/platform/ao.rs` (new, as future_rust_cop's): depth for the modern effects and SSAO.
  Glide vertices have no depth (oow 1, ooz 0.1): the two projections (0x4b96c0 terrain,
  0x4b98c2 models; out 8 bytes a point: sx, sy in 1/8 pixel, z u16) are hooked and a table
  (sx, sy) -> z gives each 3D vertex its z (89% found). `glide.rs` writes it into a second
  attachment (RG32F) while `wide::render_poly` says 3D (`glide::set_3d`); the first HUD
  primitive of a frame runs the passes, else the buffer swap (HUD off). The Glide layer adds
  a draw offset `[0x4ede5c]`, `[0x4ede60]` (1/8 pixels) to the projected points: the lookup
  takes it off (cockpit HUD modes: the 3D window's corner, (10, 10) at 800x600; without it
  no vertex was found and the cockpit had no AO). Camera from the terrain projection's view (800x600:
  3000 pixels per unit, narrow and far). Effects page, `NSTRIKE_SSAO`, `NSTRIKE_GBUFFER=depth|ao`.
  The projection may work at a multiple of the game's resolution (2026-11-29: at 640x480 its
  centre was (640, 480), the vertices in 1/16 pixels; seen after `game_files` was emptied,
  why not known; also at higher resolutions): `ao::SCALE` from the terrain projection's
  centre against grSstWinOpen's resolution (`glide::resolution`), used by `depths`,
  `depth_near` and the camera (`camera`, `view`, `centre`). Without it no vertex found its
  depth: every effect needing it (AO, shadows, lights, sunlight) was gone.
  `NSTRIKE_DEPTH_LOG=1` logs the scale, points, vertices looked up and found every 2 s.
- `src/platform/lights.rs` (new, as future_rust_cop's): dynamic lights. The game's effects are
  pyros (sequences from PYROS.PAK, global), all drawn by 0x430970 (hooked: sequence at pyro
  +0x38); `wide::alloc_poly` notes per primitive who made it (pyro sequence, else
  disp_AllocPoly_'s return address), `wide::render_poly` which is drawn. Additive 3D primitives
  (blend 1,4) of the sequences in `LIGHT_PYROS` (0-7, 0x15: fire, explosions; not 0x18/0x19
  smoke, 0x1d a boat's wake, 0x1e water spray: by colour they could not be told apart) become
  lights: depth from the projected points, for sprites the nearest one within 32 px
  (`ao::depth_near`); colour = local colour x texture rectangle mean (CPU copy `Texture::rgb`)
  x alpha by the alpha combine (the glows' constant has alpha 0: function 6, texture alpha
  minus local). Merged, 32 at most, applied after the AO (picture * (1 + 1.6 L) + 0.12 L;
  1.6 L above 1 softly limited to at most 2, a light's size factor at most 0.75, merged
  colours at most 1.5: explosions were glaring, 2026-11-12).
  The depth is made when AO or lights want it (`ao::depth_wanted`). Setting `dynamic_lights`
  (Effects page, `NSTRIKE_LIGHTS`), `NSTRIKE_GBUFFER=lights`, `NSTRIKE_LIGHT_STRENGTH`/`_REACH`,
  `NSTRIKE_LIGHT_PYROS` (hex list), `NSTRIKE_LIGHT_LOG=1` (glows by sequence). Fire keys in
  the test script: Space, Q, E after flying forward (`46000:Up*3000 49500:Space*3000`).
- `src/platform/shadows.rs` (new): sun shadows from a shadow map of the game's own triangles.
  `glide::flush` keeps the 3D triangles that write depth (gmode 1, all corners with depth) as
  casters (only when every corner found its own projected point: `ao::depths` gives a corner
  without one the others' depth; in narrow gaps between steep slopes such a caster lay far
  out of place and cast dark triangles, 2026-11-30) (batched vertices, chroma key in the constant colour's place); `post_3d` draws them
  from the sun (orthographic, 2048², view space rebuilt from screen position and depth; keyed
  and low-alpha texels cut: palm fronds) and the AO's half-resolution pass looks them up
  (3x3 hardware PCF; applied with the AO, also with it off). The sun is the game's:
  Actor3D_UpdateSun_ 0x410310 turns the light's direction `[0x503f28]` ((-147,-147,-147),
  world y up) into camera space `[0x503f2e]` (y down; it points away from the sun); read with
  the camera at the terrain's projection (`ao::sun`). A screen-space ray march came first: it
  flickered under the rotor and stayed grey whatever the strength. Off-screen casters: after
  ObjMgr_ProcessAllObj_ (0x42c088, hooked) and in pictures, `pictures::shadow_ring` draws the
  object lists of ObjMgr's visible rectangle, the tiles around it and the high-rate list once
  more; objects' primitives in the picture itself are no casters (`wide::object` in
  `draw_obj`, `glide::set_no_cast`, `no_cast_parts` of the batch): the game leaves out
  objects and triangles off its screen, a shadow popped at the screen's edge (2026-11-11; only
  the ring's tiles before). It also leaves out a model's faces turned away from the camera
  (0x411ca4, called by Actor3D_Render_ per face: normal against the view direction, unless the
  face's first byte says two-sided): in the ring every face is two-sided while it is drawn
  (`shadows::model_face`; ring faces made 57% -> 99%; the far side of the start boat cast
  nothing). The game's own flattened model shadow (Actor3D_RenderShadow_ 0x412cf8, called by
  0x431914; in mission 1 only the helicopter's) is skipped while ours are on (hooked). Lists (rows `[0x51b65c]..[0x51b654]`,
  columns `[0x51b658]..[0x51b650]`, lists at 0x507e50 + row 0x600 + column 0x18; a tile is
  2048 units) with the projection zoomed out by 2 (`wide::zoom_out`, y scale `[0x568af4]`,
  margin `[0x568afc]`, bound `[0x568b04]`), objects put back afterwards (`in_picture`); their
  primitives are tagged in disp_AllocPoly_ (`wide::casting`) and in gl_RenderPoly_ go only
  into the casters (`glide::set_cast_only`, `cast`: corners scaled back about the projection's
  centre `ao::centre`). Tried before: a guard band zooming the whole picture and widening the
  terrain trapezoid: the terrain's visibility table 0x520510 (9 x 33 x 34 cells of ~2 tiles,
  read by 0x469574/0x469098 under Rndr_TerrainRender_, strides 0x467/0x22 and limit 0x21
  fixed in ~18 functions) fits ~66 tiles at any heading, 16:9 already needs 65: streaks, then
  crashes; a memory of drawn triangles in the world (camera matrix `[0x503f6a]` 3x3 i16 4096,
  position `[0x503f54]`) lost moving things. After a logic frame (not in a picture) the ring puts the static data back
  as a picture does (copied whole, SSMem's lists left; 2026-11-30: its zoomed-out drawing
  stayed for the next logic frame, enemies took no hits at times). Mission 1: shadows ~30% of the frame rate
  (ring ~15%). Setting `shadows` (Effects page, `NSTRIKE_SHADOWS`); `shadow_quality` (Effects page,
  `NSTRIKE_SHADOW_QUALITY=low|mid|high|ultra`, `shadows::look`): map 1024/2048/4096/4096,
  PCF 3x3/5x5/5x5/5x5 taps 1/1.5/1.5/1 texels apart; low looks the shadow up in the AO's
  half-resolution pass, blurred with it (~18 px: the map's size hardly mattered), the others
  per pixel in the last pass; low without the ring (objects cast from the screen: may pop at
  its edge); `NSTRIKE_GBUFFER=shadows`,
  `NSTRIKE_SHADOW_STRENGTH` (0...1).
- `src/platform/bloom.rs` (new, future_rust_cop's): bloom, the last pass of `glide`'s
  `post_3d` (HUD not bloomed): the 3D picture copied (resolved), its bright part at half
  resolution (soft threshold 0.72, 0.5 where the depth attachment's mask G says additive), 6
  RGBA16F levels down (13 taps) and up (tent, ONE/ONE), added at strength 0.35. Needs the
  depth attachment for the mask (`ao::depth_wanted`); only pixels with depth or mask glow
  (menus, loading pictures and the cockpit panel stay over frames: the glow piled up, white). Setting `bloom` (Effects page, `NSTRIKE_BLOOM`),
  `NSTRIKE_GBUFFER=bloom` (debug view 5: the AO and lights passes draw as usual under it),
  tuning `NSTRIKE_BLOOM_STRENGTH`, `NSTRIKE_BLOOM_THRESHOLD`.
- `src/platform/heat.rs` (new, future_rust_cop's): heat shimmer after the lights, before the
  bloom. Sources from `glide`'s `add` where the lights' are (`lights::gives_light`, also with
  the lights off), size capped at `MAX_SIZE` 1200 units; the picture copied and read a few
  pixels off near them (waves rising), not where the pixel's geometry is in front of the
  source. Setting `heat_shimmer` (Effects page, `NSTRIKE_HEAT`), `NSTRIKE_HEAT_AMPLITUDE`.
- Lit smoke (`lights.rs`): smoke pyros (`SMOKE_PYROS` 0x18/0x19, additive) are tinted per
  primitive in `glide`'s `add` (`lights::smoke_tint`, vertex attribute 7 `tint`, VERTEX 24
  words) by the last picture's merged lights (`Glide::smoke_lights`, set in `post_3d`).
  Setting `lit_smoke` (Effects page, `NSTRIKE_LIT_SMOKE`), only with the lights on;
  `NSTRIKE_SMOKE_STRENGTH` (3.0).
- `src/platform/particles.rs` (new, 2026-11-12): sparks and debris at the game's explosions.
  Every pyro is made by 0x42ff50 (hooked; block at eax: +0 sequence, +4 flags, +8/+0xc/+0x10
  place x, y up, z in 1/256 units, +0x20 size up to 0x200; it returns 0 or a value that is not
  the object's address: reading +0x2c from it crashed). Sequences 0-7, 0x15 give particles:
  size < 0x100 (hits) 5 sparks, else per 0x100 24 sparks and 9 debris; pyros of one frame
  within 400 units are one; within 1500 units of an explosion of the last 45 frames one spark
  and no debris, and they count as one (a wreck flying burning made pyros all the way: debris
  without end). Parabolas worked out for the picture's time (`pictures::shown_frame`, logic
  frames), not stepped; debris rests at the ground's height under the explosion
  (Heights_GetTerrainHeight_ 0x45c4fc). Drawn by `glide`'s `post_3d` before its passes
  (`Glide::own_quads`: GrVertex written to guest memory of ours, the depth given, `own_z`;
  no light or heat from them). The view: the camera's matrix `[0x503f6a]` (i16 / 4096, the
  picture's own in pictures) and place `[0x503f54]`, focal and centre from the terrain's
  projection (`ao::view`). The terrain projection's float matrix is it / 8192 (`[0x4f3a9c]`,
  terrain points in half units): taken first, the particles were half as deep and in front of
  everything. Setting `particles` (Effects page, `NSTRIKE_PARTICLES`), `NSTRIKE_PARTICLE_LOG=1`.
- Lighting off for now (2026-12-13): the F10 Lighting page is left out of `menu::PAGES`
  (`LIGHTING` kept), the launcher has no Lighting tab; sunlight and tint are off and the tone
  mapping is Off at start whatever nstrike.toml says, unless `NSTRIKE_SUN`, `NSTRIKE_SUN_TINT`
  or `NSTRIKE_TONEMAP` are set (`sunlight::init`, `tonemap::init`). The code stays.
- `src/platform/sunlight.rs` (new, 2026-11-28; PBR since 2026-11-30, see below): lighting. The
  game lights its models by the sun but not the terrain. Its height map
  (Heights_GetTerrainHeight_ 0x45c24c: bytes at `[0x522eb0]`, rows of `[0x51f07c] + 1`,
  `[0x51f070] + 1` rows, a point every 256 units in x and z, height (byte & 0x7f) * 32, bit 0x80
  water) is a texture (RG8, compared every 30 pictures). A pixel's world place from its depth and
  `ao::view` (rot rows, cam; view y up = camera y down): terrain where it lies on the map
  (tolerance grows with the slope), water where the map says so (the primitive's material
  first, see PBR lighting). One pass `light`, before the AO. The sun's shadow takes away the
  sun's light only (`sunlight::takes_shadow`: the AO pass then leaves the shadow out). F10
  Lighting page (a switch `Row::LightOn` and a strength `Row::Light` each): settings
  `sun_light`, `sun_tint` in percent and `*_on` switches (`NSTRIKE_SUN`, `NSTRIKE_SUN_TINT`:
  these switch on too; `NSTRIKE_SUN_AMBIENT`); `NSTRIKE_GBUFFER=sun`: red terrain, blue water,
  green half the light against the albedo. Removed 2026-11-30 (the old renderer's light over
  the finished picture): the grade pass (water glint with made-up waves, haze by depth,
  contrast, saturation; their keys in old nstrike.toml files are ignored), the textures'
  relief from their brightness, the terrain's steepened slopes. Dynamic lights: with HDR the
  screen burnt out white at higher strengths: STRENGTH 1.0, ADDED 0.06, the light softly
  limited to 1 (`sum / (1 + sum)`).
- Gouraud terrain (2026-11-29): the terrain projection (0x4b96c0) gets the whole visible
  terrain as one list (~1600 points, a grid 512 apart in x and z in half units, rows of
  varying length, water points swaying). `ao::terrain_normals` finds each point's grid
  neighbours (`(x/512, z/512)` rounded), its normal by central differences, turned into view
  space (y up) by the projection's matrix (eax), turned toward the camera by the whole list's
  majority, not each point's own (a steep ridge's or a narrow gap's far wall's smooth normal
  faces away; turned round alone it pointed into the ground: dark triangles), kept by screen position
  (`Frame::normals`). `Glide::add` gives a primitive's corners these normals when all have
  one (vertex words 24..27, attribute 8; `VERTEX` 27), interpolated (noperspective) and
  written octahedron-encoded into the depth attachment's b, a (now RGBA32F; 9 none);
  `sunlight`'s `GN` reads them for terrain (else the depth's normal). Models' primitives
  (no terrain normals, depth at every corner) get their face's own normal from their corners
  (view space via `ao::view`), flat: the depth's normal from neighbouring pixels took other
  objects' and the ground's at thin leaves and edges (dark patches seemed to shine through).
  The light pass writes the picture whole, no multiply blend.
- `src/platform/tonemap.rs` (new, 2026-11-29, future_rust_cop's): HDR. The Glide target
  (color/front/aux, the MSAA renderbuffer) and the passes' copies are RGBA16F; the last pass
  of `post_3d` maps the 3D picture into 0..1 before the HUD (Off, Soft, AgX, ACES with
  exposure 0.8). Setting `tonemap` (F10 Lighting page, default aces, `NSTRIKE_TONEMAP`),
  `NSTRIKE_EXPOSURE`.
- `src/platform/stats.rs` (new, 2026-11-28, recomp_kit's): the frame rate display: fps, mean,
  longest and 99% frame time, a frame time graph (4 s, 0-20 ms), drawn by `gl::paint` in the
  window's top left corner after the screenshot (`Look::stats`); pictures counted in
  `window::show_texture` and 2D frames. Setting `show_fps` (Display page, F12 `menu::KEY_FPS`,
  not passed to the game; `NSTRIKE_STATS`; on with `NSTRIKE_SAMPLE=1`, whose log names it).
- Albedo test (2026-11-30): `NSTRIKE_GBUFFER=albedo` draws the solid 3D primitives (gmode 1)
  with the texture alone (vertex colour white; untextured ones the vertex colour's hue at full
  brightness), `=vcol` the vertex colour alone; both skip all passes. Seen in mission 1: the
  terrain's and the water's vertex colour is white (the game does not light them; the
  textures carry painted shading), models' (helicopter, palms) is a grey per face (the game's
  sun lighting, no hue): the texture alone is a clean albedo for both.
- PBR lighting (2026-11-30, replaces the factor over the game's picture): while the sunlight's
  light pass will run (`sunlight::albedo`: sun or tint on, mission, debug view 0/5), the solid
  3D primitives draw their albedo (`glide` FS uniform `albedo` 1: textured ones without the
  vertex colour, untextured ones the vertex colour / 0.7, the game's mean light). `LIGHT_FS`
  lights it: the sun (GGX specular, Lambert diffuse, shadow) and a hemispheric sky (`AMBIENT`
  0.3 of the sun; a little ground colour from below), roughness terrain 0.9, models 0.5,
  water 0.08 with Fresnel's sky reflection; the shadow terminator (a steep triangle faces away
  from the sun while its smooth normal sees it: its own ridge shadowed it whole, dark triangles):
  a face turned from the sun (normal from the depth) takes no shadow, faded in over its angle
  to the sun (-0.1..0.2; moving the lookup 300 units toward the sun did not reach past the
  mountain); a face the sun grazes is looked up nearer the sun by the depth its slope gains
  over the PCF's reach (`shadows::GLSL` `sslope`, tan at most ~6.6; it shadowed itself, steep
  triangles half dark; `NSTRIKE_SHADOW_SLOPE`, 0 off); normalised so flat ground in the sun is 1.1 times
  its albedo; bounded 0..16, NaN/infinity replaced (the water's glint passed half floats'
  range at single pixels, the bloom spread it into a flickering black square; the bloom
  skips such pixels too); gamma encoded out. `sun_light` mixes between the albedo unlit (0) and lit whole
  (100), linear (2026-11-30: it scaled the sun 0.5..1, the normalisation took it back: 10% and
  100% looked alike).
  The depth attachment: r depth, g the material for solid primitives (negative: -1 terrain,
  -2 model, 0 not known; `sunlight`'s `material`: a model is neither terrain nor water, the
  height map alone made a helicopter low over the water water), b, a the normal; written
  unblended for gmode 1 (its alpha was the normal's y since the Gouraud terrain: blended
  primitives mixed the ground's depth and normal in, models looked transparent). A model
  face's normal is given with length 2 (`Glide::add`), the terrain's with length 1.
- `src/platform/tone.rs` (new, 2026-11-30): terrain tone matching (the chequerboard). The
  terrain is a quad per grid cell (512 half units), its texture 16 x 16 texels in a 256 x 256
  atlas page (0x170000 in mission 1), tiles at a stride of 18: a gutter texel each side with
  the map neighbour's edge texel (for filtering; seen by dumping the page). Each tile is a
  picture of its own from the tile set with its own tone. `ao` keeps the projected terrain
  grid point per screen position (`ao::terrain_cell`); a primitive whose corners all are one
  gets flag 8 in its mode; the shader's `seam_offset` adds at each edge half the difference
  between the gutter's texels and the tile's own (3 along the edge), spread inwards by
  inverse distance. Tried first: tile means matched to their corners' mean (content differs:
  panels with gradients). Setting `terrain_tone` (Effects page, `NSTRIKE_TERRAIN_TONE`).
- `src/platform/zbuffer.rs` (new): a depth buffer for the 3D picture (the game's ordering
  table sorts with mistakes: triangles behind others came out in front). A DEPTH_COMPONENT32F
  renderbuffer in `Gdepth` beside the depth attachment (same samples, attached and cleared
  with it). The vertex shader writes 1 - 100 / z; `glide`'s `add` gives corners without depth
  the mean of the others (`zbuffer::fill`, at least half known) and splits batches by
  `batch_z`; `flush` tests LEQUAL, writes for gmode 1 only, the others drawn nearer by `BIAS`
  (0.4%). Without depth (HUD, menus, sprites): the game's order. Setting `depth_buffer` (Effects page,
  `NSTRIKE_ZBUFFER`).
- `launcher/` (new, 2026-12-13, after expendable_rust's; recomp_kit's needs its win32 crate):
  a workspace of its own (egui 0.38, rfd), `nstrike-launcher.exe` beside nstrike.exe. The
  game's `setup.rs`, `settings.rs`, `iso.rs`, `esa.rs` are compiled in by `#[path]` (same
  `setup::root`, nstrike.toml read with `settings::parse` and written with `render`, saved
  at every change). Tabs Game (CD image, install on a thread, folders), Display, Effects
  (as F10's pages; the Gamepad page only in the game), Saves (nstrike.toml,
  gamepad.toml, NUKEPC/data/nukepc.sav into `nstrike-backups`); Play installs if needed,
  starts nstrike.exe and closes. Own file `nstrike-launcher.cfg` (the image). Look
  (`theme.rs`) after the front end's main menu: black, double green frames joined by double
  lines, a radar scope (drawn, sweeping), white bold menu items (Windows' Arial Bold if
  there), the chosen one boxed in white, a red Play button as the menu's Help, values in
  yellow. The release workflow builds and zips it too.
- `src/main.rs`: `nstrike [NUKEPC.EXE]`; compiles (cached in `compiled.bin` beside the EXE)
  and runs it; imports without implementation stop with "import X is not implemented yet".
- `cargo run --release --example dis -- game_files/NUKEPC/NUKEPC.EXE <addr|all>` disassembles.
- Environment variables are `NSTRIKE_*` (Future Cop's `FCOP_*`): `NSTRIKE_TRACE_API` (`1`
  every import, else those whose name contains the value: `NSTRIKE_TRACE_API=glide2x`),
  `NSTRIKE_PROF`, `NSTRIKE_SAMPLE`, `NSTRIKE_DUMP`, `NSTRIKE_FPS`, `NSTRIKE_FRAMERATE`, `NSTRIKE_WATCH`, `NSTRIKE_COUNT`, `NSTRIKE_TRACE_REG`, `NSTRIKE_SHOT`
  (`{t}` in the name: a picture every 0.5 s), `NSTRIKE_INPUT` (`move@x,y` also moves
  DirectInput's mouse; with it set the window does not catch the mouse or take the foreground), `NSTRIKE_BACKGROUND`
  (the window opens inactive, as with NSTRIKE_INPUT: `with_active(false)`, no focus_window, on
  a monitor other than the primary one if there is one; as recomp_kit's), `NSTRIKE_WINDOW`.

## Commands

- `cargo build --release`, `cargo test --release` (no game files needed).
- `./target/release/nstrike.exe` from the repository: installs into `game_files/` from the
  CD image there, compiles (~1.4 s, 3081 functions) and runs.
- Releases: `.github/workflows/build.yml` (as future_rust_cop's, Windows only) runs on a tag
  `v*` (or by hand): tests, builds, zips nstrike.exe, README.md, LICENSE and
  `dist/game_files` (README.txt for players) into `nstrike-<tag>-windows-x64.zip`, a GitHub
  release with generated notes. A release build has no console window (`windows_subsystem`):
  messages to the parent console, else `nstrike.log` beside the EXE; setup errors (no CD
  image, wrong EXE) also as a message box (`main.rs` `fail`).
