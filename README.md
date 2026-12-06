# ESP32-S3 + GC9A01 圆屏 · Rust 点屏 / LVGL 工程

用 Rust（`esp-hal`）在 ESP32-S3 上驱动 1.28 寸圆形 GC9A01 屏（240×240，RGB565，SPI），并接入 LVGL。作品 1–3 可用 BOOT 键循环切换。

**作品4「魂大人」** 使用独立的离线语音固件。上电即可说一遍或两遍「魂大人」，然后说「看温度」「看时间」或「放烟花」。[构建与使用](prototypes/voice_commands/README.md) · [实板验证记录](prototypes/voice_commands/PROGRESS.md)

## 设置上电默认作品

在 [default-work.txt](default-work.txt) 中填一个数字。

| 编号 | 上电进入 |
|---|---|
| `1` | 烟花 |
| `2` | DHT11 温湿度监测站 |
| `3` | 日出频段 |
| `4` | 魂大人，自动监听唤醒词 |

设置编号后，在项目根目录运行统一构建命令。

```sh
python3 scripts/build-work.py
```

脚本按编号生成 `target/default-work/work-N.bin`。选 `4` 时使用 Arduino CLI 和 ESP-SR，生成包含语音模型的 `work-4.bin`。选 `1`–`3` 时使用 Rust。单独运行 `cargo build --release` 只适用于作品 1–3。[作品 4 构建依赖](prototypes/voice_commands/README.md#构建)

构建完成后，按[烧录合并镜像](#烧录合并镜像)操作，所选作品将在 ESP32-S3 下次启动时生效。

---

## 1. 硬件接线

屏幕型号：**M128-240240-RGB-7-V1.0**，IC 为 GC9A01，7 针，**无独立背光脚**（背光板上已接 3V3）。

| 屏幕丝印 | 功能 | ESP32-S3 引脚 | 备注 |
|---|---|---|---|
| VCC | 电源正极 | **3V3** | ⚠️ 切勿接 5V，会烧毁屏幕 |
| GND | 地 | **GND** | 必须与 ESP32 共地 |
| SCL | SPI 时钟 | **GPIO12** | SPI2 SCK |
| SDA | SPI 数据 | **GPIO11** | SPI2 MOSI |
| DC | 数据/命令选择 | **GPIO10** | |
| CS | 片选（低有效） | **GPIO9** | |
| RST | 硬件复位（低有效） | **GPIO18** | |

⚠️ 避坑：不要接 GPIO19/20（USB D-/D+）、GPIO26~32（Flash/PSRAM）、GPIO0（启动脚）。

屏幕丝印顺序（照片转正后从左到右）是 `CS / DC / RST / SDA / SCL / GND / VCC`，**不是** `RST / DC / CS / ...`，接线时按丝印文字认，别按位置猜。

DHT11 温湿度传感器（作品2、作品3）：

| DHT11 引脚 | ESP32-S3 引脚 | 备注 |
|---|---|---|
| VCC | **3V3** | 部分模块也支持 5V，但这里统一用 3V3 |
| GND | **GND** | 与屏幕、ESP32 共地 |
| DATA | **GPIO4** | 单总线，代码里已开启内部上拉；长线建议在 DATA 与 3V3 之间加 4.7kΩ 外部上拉 |

---

## 2. Rust 工具链（作品 1–3）

### Windows

这是 Xtensa 目标，不能用普通 stable Rust 工具链。本机已手动装好并使用名为 `esp` 的自定义工具链：

| 组件 | 路径 |
|---|---|
| Xtensa Rust toolchain | 通过 `rustup toolchain link esp` 注册，指向 `C:\Users\Archimedes\esp-tools\rust-esp` |
| Xtensa GCC | `C:\Users\Archimedes\esp-tools\gcc\xtensa-esp-elf\bin` |
| ESP LLVM / clang | `C:\Users\Archimedes\esp-tools\llvm\esp-clang\bin` |
| espflash | `C:\Users\Archimedes\.cargo\bin\espflash.exe` |

`rust-toolchain.toml` 指定 `channel = "esp"`；`.cargo/config.toml` 指定 target 为 `xtensa-esp32s3-none-elf` 并开启 `build-std = ["core", "alloc"]`，所以在项目目录里直接 `cargo` 就会自动用对工具链。

**换一台新机器**时需要：用 `espup install` 装 Xtensa 工具链（国内网络建议用镜像手动下载），并把 `%USERPROFILE%\.cargo\bin`、GCC `bin`、LLVM `bin` 加入 PATH，设置 `LIBCLANG_PATH` 指向 ESP LLVM 的 `lib` 目录。

确认环境正常：

```powershell
rustc --version        # 应显示 esp-1.97 之类的版本
cargo --version
espflash --version
```

> 如果新开的终端里 `cargo` 找不到：环境变量已写入用户级 PATH，但需要**重开 VS Code / PowerShell 窗口**才会生效。临时救急可在当前窗口执行：
> ```powershell
> $env:PATH = "$env:USERPROFILE\.cargo\bin;C:\Users\Archimedes\esp-tools\gcc\xtensa-esp-elf\bin;C:\Users\Archimedes\esp-tools\llvm\esp-clang\bin;$env:PATH"
> ```

---

## 3. 编译与烧录

### 烧录合并镜像

在项目根目录先构建，再烧录。两个脚本都读取 `default-work.txt`。如果板上有需保留的数据，烧录前先备份 Flash。

通过 USB 连接板子。若日志查看器正在读取串口，先点「释放串口」，等页面显示「串口已释放，可以烧录」。烧录完成后，点「重新连接」继续查看日志。

```sh
python3 scripts/build-work.py && python3 scripts/flash-work.py
```

烧录脚本会用 `espflash` 自动识别唯一的开发板串口。连接多块板时，用 `espflash list-ports` 查到端口，再运行 `python3 scripts/flash-work.py --port /dev/cu.usbmodem1101`，将示例端口换成实际端口。

作品 4 使用 `esptool` 5.3 或更新版本。脚本会先写入并校验应用和语音模型，然后检查引导程序和分区表，跳过已匹配的内容。macOS 上可自动使用 Arduino ESP32 板卡包里的 `esptool`，也可用 `--esptool` 指定路径。作品 1–3 使用 `espflash` 写入构建好的镜像。

### Cargo 构建与烧录（作品 1–3，Windows 示例）

```powershell
# 在项目根目录 C:\Users\Archimedes\Desktop\codes\lvgl 下

# 1. 编译 Release 固件
cargo build --release

# 2. 确认串口并烧录 Rust ELF（COM3 是示例）
espflash list-ports
espflash flash --port COM3 target/xtensa-esp32s3-none-elf/release/gc9a01-esp32s3
```

也可以直接用 `cargo run --release`（`.cargo/config.toml` 里配了 runner 为 `espflash flash --monitor`，会烧录并打开串口监视器）。

**烧录常见报错：**

- `No such file or directory (os error 2)` 或 `serial_not_found`。用 `espflash list-ports` 重新确认串口，macOS 上用 `/dev/cu.*` 路径。列表里没有板子时，重新插拔 USB 或换一条支持数据传输的 USB 线。
- 一直停在 `Connecting...` 或出现 `Failed to connect to the device`。如果只显示 `Connecting...`，可按 `Ctrl+C` 结束本次尝试。确认选中的是开发板，停止占用该串口的日志查看器、串口监视器或 PlatformIO 后重试。
- `Timeout while running FlashDeflData command`。这是压缩数据传输超时。烧录作品 4 时用 `python3 scripts/flash-work.py`，脚本按分区写入并关闭压缩。
- `Monitor options were provided, but --monitor/-M flag isn't set`。串口监视选项需要加 `--monitor` 才会生效。若同一次运行还报连接错误，请按连接错误排查。
- `ESP-IDF App Descriptor missing`：`esp-bootloader-esp-idf` 版本需 ≥0.6.0（本项目已固定）。

---

## 4. 怎么验证 / "单测"

这是 `no_std` 裸机固件，**没有常规 `cargo test` 单元测试环境**。验证靠"烧录 → 观察屏幕 → 看串口日志"三层：

### 4.1 编译层验证

作品 4 使用 `python3 scripts/build-work.py`，成功时会生成 `target/default-work/work-4.bin`。作品 1–3 也可直接验证 Rust 编译。

```powershell
cargo build --release
```

只要编译通过，类型/API 层面的问题就排除了。链接阶段出现 `RWX permissions` 警告属正常，可忽略。

### 4.2 串口日志验证

#### 本地日志查看器（macOS / Linux）

连接 ESP32 后，在项目根目录运行下面的命令，再打开浏览器地址。默认波特率为 115200，连接多块板时可加 `--port /dev/cu.usbmodem1101` 指定串口。[打开日志查看器](http://127.0.0.1:8765/)

```sh
python3 scripts/esp32-logs.py
```

查看器保留接收到的最新 15,000 行。搜索只筛选当前显示，点「导出全部日志」会保存缓冲区里的全部日志。点「释放串口」会暂停接收并保留已有日志，点「重新连接」后继续接收。停止进程会清空内存缓冲。

#### 串口工具（Windows 示例）

烧录后用任意串口工具打开 COM3，波特率 **115200**：

```powershell
# PowerShell 临时抓 5 秒日志
$p = New-Object System.IO.Ports.SerialPort('COM3',115200)
$p.Open(); Start-Sleep -Milliseconds 5000
$p.ReadExisting(); $p.Close()
```

正常应看到：
```
ESP32-S3 + GC9A01 7-pin round display
display initialized; flashing red/green/blue
```
看到这些说明程序跑起来了。若串口无输出，多半是复位时序问题（芯片停在下载模式），断电重新上电即可，不代表固件坏了。

### 4.3 屏幕点屏验证（最直观）

当前 `src/main.rs` 的循环会让屏幕依次刷 **红 → 绿 → 蓝**，每色 1 秒：

- ✅ 三色正常切换 → 接线、初始化、SPI 全部正常，可以接 LVGL。
- ❌ 全黑 / 淡蓝细纹且不动 → 接线错位或供电问题，回第 1 节逐根核对。
- ❌ 显示青 / 紫 / 黄（红绿蓝的反色）→ 屏幕 INVON 状态不匹配，代码里 `Builder` 需保留 `.invert_colors(ColorInversion::Inverted)`。
- ⚠️ 能看到一条线从上到下扫描 → GC9A01 是边写 RAM 边显示、无双缓冲，属正常现象；提 SPI 频率可减轻，真正的整体切换要靠 LVGL 局部刷新。

### 4.4 三个作品与圆屏预览

**作品1（烟花）**：中文 **"田红悦我爱你"** + 黄色按钮 **"放烟花"**，上半屏放烟花。
**作品2（温湿度）** 显示日期、双列温湿度和时分秒。
**作品3（日出频段）** 使用日出山景（蓝色晨空、上橘红下浅金的太阳、山脊暖色描边）、七段温度、北京时间、整数相对湿度、日期与星期。首次采样及读取失败时显示短横线，成功后恢复读数。打开根目录的 `preview.html` 即可离线查看，右侧「日照版本」可切换当前日出固件与旧版日落图稿；选择「1:1」可按 240 个浏览器像素核对布局。

作品3的底图、数字及小字由 `design/solstice/draw.py` 生成。脚本一次导出三份产物：`atlas.js`（日出，固件/预览默认）、`atlas_sunset.js`（旧版日落，仅预览切换用）和 `dial.rgb565`（日出像素包，编入固件）。固件从 Flash 读取 RGB565 图块，网页从同一套量化后的像素绘制。修改图稿后，在装有 Pillow 以及脚本所列 macOS 字体的环境运行 `python3 design/solstice/draw.py`，再构建固件。常规构建直接使用仓库内的素材。

本次准备的 16 MB ESP32-S3 合并镜像位于 `target/solstice/solstice-esp32s3-16mb.bin`，写入起始地址为 `0x0`。在项目目录可用以下命令烧录：

```bash
espflash write-bin --chip esp32s3 0x0 target/solstice/solstice-esp32s3-16mb.bin
```

操作方式（屏幕无触摸，全部用 BOOT 键 GPIO0）：

- **短按 BOOT**（< 1 秒）：作品3 → 作品1 → 作品2 → 作品3 循环切换
- **长按 BOOT**（≥ 1 秒）：在作品1里发射烟花（其他作品只响应短按切换）
- 屏幕按钮的 `Event::Clicked` 回调仍保留，但无触摸时实际用不到

验证方式：

- ✅ 短按 BOOT 能循环显示三个作品 → 作品管理状态机正常（画面上没有"作品"字样）
- ✅ 作品2显示类似 `26.5℃` / `40.7%` → DHT11 + 大字库全线打通
- ✅ 串口每 2 秒打印 `DHT11: temperature=26.5C humidity=40.7%` → 传感器读数正常
- ❌ 串口一直 `DHT11: read failed` → 检查 GPIO4 接线、共地；长线加 4.7kΩ 上拉
- ❌ 中文显示成方框/空白 → 字库没编进来或没加 `--no-compress`，检查 `fonts/font_cn.c` 和 `build.rs`
- ❌ 屏幕还是红绿蓝 → 烧录的是旧固件，重新烧
- ❌ 屏幕全黑但串口有 `LVGL UI ready` → flush 回调有问题，检查颜色转换/区域坐标
- ❌ 编译期报链接错误 `dangerous relocation: call8 ... memmove` → `.cargo/config.toml` 里的 `CFLAGS_xtensa_esp32s3_none_elf = "-mlongcalls"` 丢了，补回去
- ❌ 链接报 `region DRAM0_0 overflowed` / 段溢出 → 堆太大，把 `heap_allocator!(size: ...)` 调小（P1 后为 112KB + 64KB reclaimed）

### 4.5 中文文字 / 烟花怎么改

- **改中文内容**：改 `src/ui.rs` 里对应的字符串字面量（如 `"田红悦我爱你"`、`"放烟花"`、`"温度"`）。`CString` 转换已封装在 `src/capi.rs`，UI 层只传 `&str`。字库只含生成时列的字符——要加新字，用下面命令重新生成。
- **重新生成中文字库（28px，标签用）**：
  ```powershell
  npx -y lv_font_conv@1.5.3 --font "C:/Windows/Fonts/simhei.ttf" --size 28 --bpp 4 `
    --no-compress --format lvgl `
    --symbols "田红悦我爱你点放烟花温度湿度实时监测作品一二无数据℃%0123456789:.-" `
    --lv-font-name lv_font_cn -o fonts/font_cn.c
  ```
- **重新生成大号数字字库（28px，温湿度数值用）**：
  ```powershell
  npx -y lv_font_conv@1.5.3 --font "C:/Windows/Fonts/simhei.ttf" --size 28 --bpp 4 `
    --no-compress --format lvgl --symbols "0123456789℃%.-:" `
    --lv-font-name lv_font_num28 -o fonts/font_num.c
  ```
- **重新生成 DS-Digital 时钟字库（32px，仅底部 HH:MM:SS 用）**：
  ```bash
  npx -y lv_font_conv@1.5.3 --font "/path/to/DS-Digital.TTF" --size 32 --bpp 4 \
    --no-compress --format lvgl --symbols "0123456789:-" \
    --lv-font-name lv_font_time32 -o fonts/font_time32.c
  ```
  ⚠️ 改字号需同步改 `build.rs` 的字体路径、`font_cn.c` 的 `extern` 与 `cnfont_time_setup()` 里的字体指针；DS-Digital 没有 `℃` / `°` 字形，所以温湿度数值仍用 `font_num.c`（simhei）。旧的 `fonts/font_time24.c` 已不再编译，仅作备份。

  ⚠️ **必须加 `--no-compress`**：默认生成的字库是 RLE 压缩格式（`.bitmap_format = 1`），而本项目 LVGL 配置里 `LV_USE_FONT_COMPRESSED = 0`，会导致字形描述符能排版、但取不到位图，表现就是**汉字完全不显示**。生成后请把 C 辅助函数块（`cnfont_install` / `cnfont_label_setup` / `cnfont_num_setup` / `cnfont_set_bg`）重新接回 `font_cn.c` 末尾的 `#endif` 之前（可用 `fonts/font_cn.c.bak` 复制）。
  然后 `cargo build --release` 会自动通过 `build.rs` 重新编译两个字库。
- **可视化调样式（不用反复烧录）**：用浏览器打开项目根目录的 `preview.html`，它模拟 240×240 圆形屏，作品3默认打开，支持模拟读数和离线状态。切到作品1或作品2后，拖滑块即可预览字号、位置、配色；点"导出当前参数"拿到数值后告诉我，我同步进固件。注意浏览器字体与 LVGL 字库度量略有差异，最终以实物为准。
- **改烟花参数**：`Fireworks::explode()` 里的 `palette` 改配色，`speed`/`life` 改速度和持续时间；`main()` 循环里的 `delay.delay_millis(16)` 改帧率。

---

## 5. LVGL 实现要点（改 UI 时参考）

用的绑定是 `lvgl 0.6.2`（对应 LVGL 8.3 C 源码，内置在 `lvgl-sys` 里，不用联网）。

关键配置在 `Cargo.toml`：
```toml
lvgl = { version = "0.6.2", default-features = false,
         features = ["alloc", "unsafe_no_autoinit", "use-vendored-config", "embedded_graphics"] }
```
- `alloc`：让 LVGL 用 `esp-alloc` 提供的堆（128KB）
- `unsafe_no_autoinit`：裸机必须开，代码里手动调 `lvgl::init()`
- `use-vendored-config`：用内置 `lv_conf.h`（16 位色、48KB LVGL 内存、非 custom tick）
- `embedded_graphics`：绕过 0.6.2 的一个 bug（pointer 模块无条件依赖它）

核心件（按模块）：
1. **flush 回调**（`display.rs`）：LVGL 把要刷的区域和颜色交给 `flush()`，里面转成 `Rgb565` 后调 `panel.set_pixels()` 写屏。⚠️ 不要自己调 `lv_disp_flush_ready()`，0.6.2 的 `Display::register` 会自动调。⚠️ SPI 传输**必须在临界区外**：一帧 19.2KB @40MHz 要 ~4ms，关中断会饿死 WiFi/RTOS tick（做法是临界区里 `take()` 出 panel，传完放回）。
2. **draw buffer**：`DrawBuffer<240*40>` = 40 行条带（19.2KB），partial 刷新。
3. **tick**：主循环里 `Timer::after(16ms)` + `lvgl::tick_inc(16ms)` 推进 LVGL 时钟（约 60FPS，配合烟花动画）。
4. **主循环**（`main.rs`）：每轮 `lvgl::tick_inc(16ms)` + `lvgl::task_handler()`；轮询 BOOT 键边沿（短按切换作品、长按放烟花），每 2 秒读一次 DHT11。
5. **作品管理**（`work.rs` + `ui.rs`）：`WorkManager` 管理 `Work::Fireworks` / `Work::Weather` / `Work::Solstice`，`apply_work()` 通过 `LV_OBJ_FLAG_HIDDEN` 隐藏/显示各作品的控件；界面上不显示作品名称。
6. **中文字库**：`fonts/font_cn.c`（28px 中文标签）和 `fonts/font_num.c`（28px 数字/℃/%）均由 `lv_font_conv --no-compress` 生成，再由 `build.rs` 用 cc 编成 `libcnfont.a`，通过 `capi.rs` 的 C 辅助函数把字体/颜色/文本应用到控件。
7. **Canvas 烟花**（`fireworks.rs`）：上半屏一个 `Canvas`（240×120 RGB565 buffer 从堆分配），`Fireworks` 结构体管理火箭 + 粒子（xorshift PRNG + SIN256 查表，不用 libm），`render()` 用 `lv_canvas_set_px_color()` 逐点画，`lv_obj_invalidate()` 触发重绘。渲染前先在短临界区里快照粒子数组，绘制在临界区外做。
8. **DHT11 驱动**（`dht11.rs`）：`Flex` 双向引脚实现单总线时序：20ms 起始低电平 → 响应脉冲 → 40bit 数据（高电平 ~10 计数=0，~32 计数=1，阈值 20）→ 校验和。**采样段（ACK + 40bit，约 4ms）在临界区内完成**：一个 20µs 的 WiFi ISR 就能把 0 读成 1；4ms/2s 只有 0.2% 占空比。失败按阶段分类返回 `DhtError`（`NoResponse`/`StuckLow`/`Checksum`…），作品3连续失败 3 次（≈6s）才画横杠，避免偶发一次失败就闪成 `---`。

`build_ui()`（`ui.rs`）里用 `Label::new()` / `Btn::new()` 建控件，`set_align(Align::Center, x, y)` 定位，`set_size(w, h)` 设大小；所有 `lv_*` 裸调用与 `CString` 都在 `capi.rs` 里。按钮的点击回调用 `btn.on_event(|_, event| ...)` + `matches!(event, Event::Clicked)`。

---

## 6. P1：WiFi + SNTP 授时（2026-12-01 实测通过）

开机后自动连 2.4GHz WiFi → DHCP → UDP 123 取 UTC → `+8h` 显示北京时间；**断电再上电也会重新授时**，不再退回编译时刻。显示层（三段式表盘）与 P0 完全一致。

### DHT11 温度上报（HTTPS）

目标接口是 `https://haoguozhi.com/api/temperatures/report/`，所以固件内是 **DNS + TLS 1.3 + 手写 HTTP/1.1**（`embedded-tls`），不是明文 HTTP。

在 `.env.local` 里配置主机名（端口默认 443，可写 `host:port`；也接受纯 IPv4 字面量以跳过 DNS）。多台设备用不同的 `TEMPERATURE_DEVICE_NAME`，名称只允许英文字母、数字、`-`、`_`、`.`、`@`，默认 `esp32-s3`。

```bash
TEMPERATURE_SERVER=haoguozhi.com
TEMPERATURE_DEVICE_NAME=esp32-s3
```

WiFi 连通后，后台任务每 20 秒把最近 5 秒内取到的 DHT11 温度 POST 上去：JSON body `{"device_name":"esp32-s3","temperature":23.7}`。无有效读数、掉线、请求失败都只跳过本轮，下个周期重试。串口日志依次是：

```
TEMP: heap free after TLS buffers = 52992 B
TEMP: reporting every 20 s to https://haoguozhi.com:443/api/temperatures/report/
TEMP: TCP connected, starting TLS handshake
TEMP: TLS handshake ok
TEMP: reported 23.7C via 124.223.88.122
```

`TEMPERATURE_SERVER` 为空时上报关闭，启动日志会打印 `TEMP: reporting disabled (...)`。

> ⚠️ **证书不校验**：目标服务器是 RSA-2048 证书链，`no_std` 下没有可用的 RSA 证书验证器，因此用 `UnsecureProvider`（embedded-tls 会跳过链路校验和 `CertificateVerify`）。流量是加密的，但同网段的主动 MITM 可以冒充服务器。对温度遥测可以接受；要收紧就给接口换 ECDSA P-256 证书并接真实 `TlsVerifier`，或让局域网内主机代做 HTTPS 转发。

> ⚠️ **TLS 缓冲必须从堆分配**：主线程栈 = RWDATA 中 `.bss` 之后的剩余空间（esp-hal `ld/sections/stack.x`），18.7 KB 的静态缓冲会把栈从 ~85 KB 压到 ~66 KB，导致 WiFi 连接时栈溢出（`InstrError`，PC 落在堆数组里）。见 `doc/CODE_CONVENTIONS.md` R11。

**依赖组合**：`esp-hal 1.2.3` + `esp-radio 1.0.0-beta.1` + `esp-rtos 0.4.0` + `embassy-net 0.9`（`tcp`+`dns`） + `embedded-tls 0.19` + `embassy-executor 0.10` + `esp-alloc 0.11`。
旧的 `esp-wifi 0.15.x` **不能**用在 esp-hal 1.2.x（它依赖已被移除的 `esp-hal/__esp_wifi_builtin_scheduler` 特性），别再往回切。

**凭据**：仓库根目录 `.env.local`（已 gitignore、权限 600）：
```
WIFI_SSID=你的2.4G名称
WIFI_PASS=你的密码
```
编译时必须**显式注入**，否则 `option_env!` 拿到空值，固件会打印 `P1: no WiFi credentials compiled in -> BUILD_EPOCH fallback` 并退回 P0 时钟；`build.rs` 也会输出 `cargo:warning` 提醒。凭据以明文编进固件镜像，别把镜像外传。

**编译与烧录（作品 1–3，macOS）**。如果终端找不到 `xtensa-esp32s3-elf-gcc` 或 `libclang.dylib`，先执行下面的工具链设置。
```bash
# 1) 工具链环境变量（.cargo/config.toml 里还是 Windows 路径，用 shell 覆盖）
export ESP="$HOME/.rustup/toolchains/esp"
export GCC="$ESP/xtensa-esp-elf/esp-16.1.0_20260609/xtensa-esp-elf"
export CLANG="$ESP/xtensa-esp32-elf-clang/esp-21.1.3_20260408/esp-clang"
export PATH="$GCC/bin:$PATH"
export LIBCLANG_PATH="$CLANG/lib"
export BINDGEN_EXTRA_CLANG_ARGS="--sysroot=$GCC -isystem $GCC/xtensa-esp-elf/include -isystem $GCC/lib/gcc/xtensa-esp-elf/16.1.0/include"
export CROSS_COMPILE=xtensa-esp32s3-elf-
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"

# 2) 注入凭据后编译、烧录
set -a; source .env.local; set +a
cargo build --release
espflash list-ports
# 用上一步查到的板子串口替换示例路径
espflash flash --port /dev/cu.usbmodem1101 \
  target/xtensa-esp32s3-none-elf/release/gc9a01-esp32s3
```

**串口验收关键字**（软复位后约 10~20 秒出现）：
```
P1: WiFi + SNTP tasks started (credentials injected at build time)
P1: WiFi connected ConnectedInfo { ssid: "OU2G", channel: 11, authmode: Wpa2Personal, ... }
P1: DHCP address Cidr { address: 192.168.0.107, prefix_len: 24 }
P1: SNTP ok UTC=... local=12.01 09:09:36 周二
```

**实现要点**：`esp_rtos::start()` 必须在 radio 初始化前调用；`main` 改成 `#[esp_hal::main] async fn main(spawner: Spawner)`，主循环把 `delay_millis(16)` 换成 `Timer::after(16ms).await`（协作式，否则网络任务被饿死）。NTP 用硬编码 IP（`203.107.6.88` / `119.28.183.184`）省掉 DNS，手写 48 字节 SNTPv4；成功后写 `UTC_ANCHOR = utc - 单调 uptime`（Xtensa 无 64 位原子，用 `critical_section::Mutex<RefCell<u64>>`）。30 分钟重同步、失败 30s 重试、断网保持本地走时。开机到首次授时之间约 10~20 秒显示 `BUILD_EPOCH` 兜底时间。

## 7. 项目结构

```
Cargo.toml              # 依赖（esp-hal / mipidsi / lvgl / lvgl-sys / cty 等）
rust-toolchain.toml     # 指定 esp 工具链
.cargo/config.toml      # target / build-std / runner / LVGL 交叉编译环境变量
build.rs                # 用 cc 编译 4 个字库 .c 成 libcnfont.a；注入 BUILD_EPOCH / WiFi 凭据依赖
fonts/font_cn.c         # 28px 中文字库（中文标签 + 数字 + ℃/%）
fonts/font_num.c        # 28px 大号数字字库（温湿度数值）
src/main.rs             # 入口：硬件初始化、主循环时序、工作切换调度（250 行）
src/board.rs            # 引脚/几何常量、rgb565 打包、接线说明
src/capi.rs             # 唯一的 LVGL/C FFI 边界（所有 unsafe 集中在此）
src/display.rs          # GC9A01 面板静态 + LVGL flush 回调
src/clock.rs            # 时间锚点（BUILD_EPOCH/SNTP）、日期换算、1 Hz 刷新
src/fireworks.rs        # 作品1：粒子模型 + canvas 渲染
src/ui.rs               # 三个作品的控件树、显示/隐藏、读数上屏
src/work.rs             # Work 枚举与切换
src/net.rs              # P1：WiFi STA + DHCP + SNTP 任务
src/temperature.rs      # DHT11 读数 HTTPS 上报（DNS + TLS 1.3 + POST /api/temperatures/report/）
src/dht11.rs            # DHT11 单总线驱动（GPIO4）
.env.local              # WiFi 凭据（gitignore，编译期注入）
fonts/font_date13.c     # 13px 日期星期小字库
fonts/font_time32.c     # 32px DS-Digital 数码管时钟字库（HH:MM:SS）
design/solstice/        # 作品3的源图稿、RGB565 像素包和预览图集
src/solstice.c          # 作品3的 LVGL 图层与动态数字
preview.html            # 圆屏样式实时预览（默认作品3）
doc/                    # 技术设计文档 + CODE_CONVENTIONS.md（代码规约）
scripts/check-size.sh   # 单文件 400 行上限检查
README.md               # 本文档
.gitignore              # Git 忽略规则（target/、备份、临时文件等）
.workbuddy/memory/      # 开发过程记录（排坑笔记）
```

**代码规约见 [`doc/CODE_CONVENTIONS.md`](doc/CODE_CONVENTIONS.md)**：单文件 ≤400 行、`unsafe` 只允许出现在 `capi.rs`（FFI）与两处 `Send` 断言、禁止 `static mut`、临界区 ≤500 µs、时序驱动采样段必须关中断。改代码前请先读一遍。

---

## 8. 关键坑位备忘

1. **GC9A01 反色**：这块模块默认 INVON，mipidsi 默认 `ColorInversion::Normal`，必须显式设 `Inverted`，否则红绿蓝显示为青紫黄。
2. **GC9A01 红蓝顺序**：这块模块的面板实际是 BGR 子像素顺序，mipidsi 默认 `ColorOrder::Rgb`，必须显式设 `ColorOrder::Bgr`；否则作品3的太阳/七段数字/RH 薄荷绿会全部按红蓝互换显示（暖色→浅蓝、薄荷→黄绿），预览页与实屏颜色对不上。
3. **引脚映射**：代码里的 GPIO 必须和接线完全一致（见第 1 节），DC/CS/RST 接错会导致屏幕不显示但串口正常。
4. **app descriptor**：`esp-bootloader-esp-idf` 必须 ≥0.6.0，否则烧录报 `ESP-IDF App Descriptor missing`。
5. **heap allocator**：`esp_alloc::heap_allocator!` 必须写在 `main()` 函数体内，不能放模块顶层。
6. **SPI 频率与 buffer**：飞线接触不良时高频率会出细纹；接线正确后 40MHz 稳定。mipidsi scratch buffer 从 512B 提到 4096B 可显著减少 CS 切换次数、提升刷新速度。
7. **LVGL init**：`unsafe_no_autoinit` 模式下必须先手动 `lvgl::init()`，且 `Display::register` 的回调里**不要**自己调 `lv_disp_flush_ready`（底层会自动调）。
8. **LVGL 交叉编译环境变量**：`.cargo/config.toml` 里固化了 `CROSS_COMPILE`、`LIBCLANG_PATH`、`BINDGEN_EXTRA_CLANG_ARGS`（给 bindgen 找标准 C 头文件）、`CFLAGS_xtensa_esp32s3_none_elf = "-mlongcalls"`（解决 Xtensa call8 跳转超范围）。这些不能删，否则 LVGL 编译/链接失败。
9. **LVGL 控件名**：生成的 API 里按钮叫 `Btn`（不是 `Button`）；`set_size`/`set_align` 来自 `Widget` trait，需 `use lvgl::Widget`。
10. **`cargo` 找不到**：用户级 PATH 已配好但要重开终端生效；见第 2 节的临时救急命令。
11. **中文字库**：LVGL 内置字体只有 ASCII，中文必须用 `lv_font_conv` 生成子集字库。字体 C 文件不能靠 lvgl-sys 的 `LVGL_FONTS_DIR`（其 build script 的 `PWD` 指向 registry 目录，不可靠），改用项目自己的 `build.rs` + cc 编成独立 `libcnfont.a`。`Font`/`Style` 在 lvgl 0.6.2 里没在 crate 根导出，直接用底层 FFI `lv_obj_set_style_text_font/color` 更简单。
12. **堆大小（P1 后已调整）**：Canvas buffer + LVGL 内存 + draw buffer 都从 `esp_alloc` 堆出；单块堆设 256KB 会 `DRAM0_0` 溢出。现在用 `esp-alloc 0.11` 的**多区域堆**：`heap_allocator!(size: 112KB)`（dram_seg）+ `heap_allocator!(#[ram(reclaimed)] size: 64KB)`（dram2_seg，2nd-stage bootloader 释放后本来闲置）= 176KB。实测 `.bss 178,512B`、栈仍余 97,048B，链接通过。别盲目加大常规堆。
13. **no_std 无三角函数**：`f32::sin/cos` 在 no_std + Xtensa 下不可用（需要 libm），烟花方向改用 SIN256 定点查表；按钮点击用 `on_event` + `Event::Clicked`，但屏幕无触摸，主要靠 GPIO0 BOOT 键短按/长按。
14. **DHT11 位宽阈值**：本板上 `delay_micros(1)` 实测约 3µs，0 位高电平约 10 个计数、1 位约 32 个计数，所以判 1 的阈值是 **20**，不是理论上的 45。首次上电第一次读取常失败，之后稳定。
15. **DHT11 全 0 假成功**：断路/悬空时可能读到 5 字节全 0 且校验和恰好为 0，驱动里已显式过滤 `humidity==0 && temperature==0`。

---

## 9. Git 仓库

项目已执行 `git init`，默认分支为 `master`。`.gitignore` 已忽略：

- `target/`（编译产物）
- `*.bak` / `*.rs.bk` / `*.tmp` / `*.log`（备份与临时文件）
- `.vscode/` / `.idea/` / `.DS_Store` / `Thumbs.db`

尚未做首次提交。准备好后执行：

```powershell
git add .
git commit -m "Initial: LVGL works on ESP32-S3 with GC9A01 and DHT11"
```
