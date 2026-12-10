# 作品 4 · 魂大人

圆屏显示白色轮椅图标时，设备正在待唤醒。对着 INMP441 说一声「魂大人」。屏幕出现「请说口令」后，5 秒内说「看温度」「看时间」或「放烟花」。也可以连喊两声「魂大人」。两声分开识别时，窗口从第二声重新计时。一次唤醒执行一条命令，超时或执行完毕后可再次唤醒。

作品 4 的固件上电就监听，识别、计时和屏幕反馈都在板上完成，全程免按 BOOT。它使用 ESP-IDF / Arduino 和 ESP-SR 独立构建。原有三个作品仍由根目录的 Rust 工程构建。临时实测和恢复情况见 [实机记录](PROGRESS.md)。

| 口令 | 圆屏反馈 | 数据来源 |
|---|---|---|
| 看温度 | 温度数值或「等待读数」 | GPIO4 上的 DHT11 每 2.2 秒采样一次，有效读数最多保留 6.5 秒 |
| 看时间 | 每秒更新的北京时间，或「等待校时」 | 板上系统时钟加 UTC+8，开机后可通过 Wi-Fi 或 USB 自动授时 |
| 放烟花 | 火箭升起，再绽开彩色粒子 | 本地绘制动画，动画期间仍可再次唤醒 |

## 接线与识别

| INMP441 丝印 | ESP32-S3 / 面包板 |
|---|---|
| VDD | 与 ESP32 3V3 相连的正电源轨 |
| GND、L/R | 与 ESP32 GND 相连的地轨，选择左声道 |
| SCK | GPIO5，I²S 位时钟 |
| WS | GPIO6，I²S 字选择 |
| SD | GPIO7，ESP32 数据输入 |

| MAX98357 丝印 | ESP32-S3 / 面包板 |
|---|---|
| VIN | 与 ESP32 5V 相连的正电源轨 |
| GND | 地轨 |
| BCLK | GPIO5，与麦克风 SCK 同一条线 |
| LRC | GPIO6，与麦克风 WS 同一条线 |
| DIN | GPIO8，ESP32 数据输出 |
| SD | 接 5V 正电源轨，高于 1.44 V 取左声道；悬空会被内部 100 kΩ 下拉关断 |
| GAIN | 悬空，9 dB；直接接 GND 为 12 dB，增益上电锁存 |
| SPK+ / SPK− | 扬声器两根线，BTL 差分输出，负端不可接 GND |

两条时钟线各分叉一次即可同时驱动麦克风和功放，两个模块都是从机，并联不影响电平。面包板中间孔区同一列 5 孔相通，适合做这种一分二；模块的 7 根排针也可以直接插在同一行。功放是 BTL 输出，喇叭线只能进绿色端子，不能插到 LRC / BCLK / DIN / GAIN / SD / GND / VIN 排针上。

沿用 GC9A01 的 CS 9、DC 10、MOSI 11、SCK 12、RST 18。麦克风与功放共用 I²S，屏幕的 SPI 各用自己的时钟线。[面包板接线图](../../doc/INMP441-ESP32-S3接线指南.html)

实测板为 16 MiB Flash、8 MiB OPI PSRAM。麦克风采用 16 kHz Philips I²S，从 32 位立体声时隙提取左声道并转换为有符号 16 位 PCM。单麦 AFE 和中文 MultiNet 7 持续处理声音。词表包含「魂大人」的一遍和连读两遍两种拼音序列。待唤醒时忽略三条动作口令。串口输出识别事件和资源统计，音频只在内存中处理。

## 语音播报

MAX98357 与麦克风共用 `I2S_NUM_0` 的 BCLK 和 WS，发送通道必须和接收通道在同一次 `i2s_new_channel()` 里申请（见 `voice_audio.cpp`）。因为时钟共用，播放采样率也被锁在 16 kHz，播报语音够用，放音乐会明显发闷。

播报内容由 `tools/make_clips.py` 用 macOS `say`（Tingting）和 `afconvert` 生成 16 kHz 单声道 16 位 PCM，共 18 段约 296 KiB，写入 `voice_clips.h` 与 `voice_clips_data.c`。板上没有 TTS 引擎，「当前温度二十三度」这类句子由单字片段按数字读法拼接而成，片段之间留 30 ms 静音。

- 「看温度」播报 `当前温度` + 读数 + `度`；读数过期时播报「还没有温度读数」。
- 「看时间」播报 `现在时间` + 时 + `点` + 分 + `分`；未校准时播报「时间还没有校准」。
- 播放期间 `voiceAudioSetSpeaking(true)` 让采音任务喂静音，播完再放 200 ms 静音才恢复，避免喇叭声被识别成口令。
- 播放任务固定在 core 1、优先级 3，队列长度 2，队满时丢弃并打印 `VOICE speak dropped`。

重新生成素材：在仓库根目录运行 `python3 prototypes/voice_commands/tools/make_clips.py`。数据放在 `.c` 文件里，`scripts/check-size.sh` 只扫描 `*.cpp` / `*.h` / `*.ino`，所以不会触发 400 行限制。

默认 `VOICE_STAGE=1`。ESP-SR 2.4.6 启动时会跳过模型包里的单行兼容记录并报告一次拒绝。随后应用以 BPE 拼音子词注册正式词表，可用 `VOICE words count=5 rejected=0` 核对。后续阶段根据实机数据评估。[语音唤醒技术设计](../../doc/作品4语音唤醒技术设计文档.html)

## 构建

实测环境为 ESP32 Arduino Core 3.3.10-cn、ESP-IDF 5.5.4、ESP-SR 2.4.6。Arduino 库使用 Adafruit GC9A01A 1.2.0、GFX 1.13.0、BusIO 1.17.4、DHT sensor library 1.4.7、Unified Sensor 1.1.15。

首次构建时，把官方模型 ZIP 保存为项目根目录下的 `.voice-deps/esp-sr-2.4.6.zip`。Arduino 库可装在 Arduino 的库目录，也可解压到 `.voice-deps/libraries/`。这两个本地依赖路径由 Git 忽略。[乐鑫 ESP-SR 2.4.6 原始 ZIP](https://components-file.espressif.com/components/espressif/esp-sr/2.4.6/espressif__esp-sr-v2.4.6.zip)

把 `default-work.txt` 设为 `4`，在项目根目录运行 `python3 scripts/build-work.py`。脚本生成包含应用和模型的 `target/default-work/work-4.bin`。在 macOS 上，脚本会查找 PATH 中的 Arduino CLI，也支持 `/Applications/Arduino IDE.app` 自带的 CLI。可用 `--arduino-cli`、`--arduino-libraries` 和 `--esp-sr-archive` 指定其他位置。

### 单独编译与模型打包

在仓库根目录执行。额外库目录可通过 Arduino CLI 的 `--libraries` 指定。模型打包工具会核对下载包的 SHA-256。[乐鑫 ESP-SR 2.4.6 原始 ZIP](https://components-file.espressif.com/components/espressif/esp-sr/2.4.6/espressif__esp-sr-v2.4.6.zip)

```sh
mkdir -p target/voice-commands
arduino-cli compile \
  --fqbn 'esp32:esp32:esp32s3:PSRAM=opi,FlashSize=16M,USBMode=hwcdc,CDCOnBoot=cdc,PartitionScheme=huge_app' \
  --build-property upload.maximum_size=3145728 \
  --build-path target/voice-commands/build prototypes/voice_commands
python3 prototypes/voice_commands/tools/pack_models.py \
  /path/to/espressif__esp-sr-v2.4.6.zip target/voice-commands/cn-model.bin
```

`build/voice_commands.ino.bin` 是应用，`build/voice_commands.ino.partitions.bin` 是分区表。模型由上面的打包命令单独生成。实验布局见 [partitions.csv](partitions.csv)。本次使用本板已核实空闲的区域，应用位于 `0x600000`、模型位于 `0x900000`。Arduino IDE 的普通上传流程可能覆盖原应用，也不会自动安装这个外置模型。复现实验应先备份全片并核对目标区域，再写入和校验应用、模型，最后切换分区表。

## 校时与串口

使用 `scripts/build-work.py` 构建时，作品 4 会读取环境变量或项目根目录 `.env.local` 中的 `WIFI_SSID` 和 `WIFI_PASS`。烧录后，开发板上电会在后台连接 2.4 GHz Wi-Fi 并通过 SNTP 校时，不需要电脑一直连接。串口出现 `VOICE clock synced via SNTP` 表示授时成功。使用 `WIFI_SSID= python3 scripts/build-work.py` 可构建仅通过 USB 校时的版本。带 Wi-Fi 配置的固件镜像含本地凭据，请保存在本机。

USB 日志查看器连接后也会自动用电脑时间校时。网络中断或拔掉数据线时，只要开发板持续供电，已校准的时钟会继续走时。完全断电后需要重新获得时间源。

也可以手动向 115200 波特的 USB 串口发送 `T` 加 10 位 Unix UTC 秒数和换行，成功返回 `VOICE clock synced`。先释放日志查看器的串口，再将下列示例端口换成实际端口。

```sh
printf 'T%s\n' "$(date +%s)" > /dev/cu.usbmodem1101
```

发送 `?` 可查询识别器与堆内存状态。日志中的 `wake_ms` 从判定唤醒开始计时，`infer_us` 只计最后一帧模型调用。两项均不能直接衡量从用户说完到屏幕反馈的延迟。

发送 `M` 即时查看电平和音频计数，`P` 查看管线和阶段，`R` 清零计数。日志查看器停止读取时，USB 日志会按缓冲余量丢弃，采音和识别继续运行。

## 意图分发规划

1. 识别层沿用词表将模型命令 ID 转为 `VoiceIntent`，继续负责置信度、唤醒窗口和防重复。只有通过判定的业务意图进入现有 FreeRTOS 队列。唤醒、超时和音频故障仍作为语音会话事件处理。
2. 在主循环一侧引入 `intent_dispatcher`，集中分发「看温度」「看时间」「放烟花」。温度处理器读取已有采样和新鲜度，时间处理器读取时钟及校时状态，烟花处理器请求启动已有动画。处理器返回结果或状态，圆屏代码负责渲染。
3. 第一阶段迁移现有三条命令，保留唤醒窗口、执行一次后关闭窗口和动画期间可唤醒的行为。验收覆盖无唤醒时拒绝命令、每次唤醒只执行一条、温度过期、时钟未同步与恢复校时，以及烟花期间再次唤醒。以后若加入耗时动作，再为对应处理器引入后台任务和结果队列。
