//! P1: WiFi STA + DHCP + SNTP. Replaces the build-time clock anchor with the
//! real UTC time; without credentials the firmware silently keeps BUILD_EPOCH.

use core::net::Ipv4Addr;

use embassy_executor::Spawner;
use embassy_net::{
    udp::{PacketMetadata, UdpSocket},
    Runner, Stack, StackResources,
};
use embassy_time::{with_timeout, Duration as EmbassyDuration, Timer};
use esp_hal::rng::Rng;
use esp_radio::wifi::{
    sta::StationConfig, AuthenticationMethodConfig, Config as WifiConfig, ControllerConfig, Interface,
    WifiController,
};
use esp_println::println;

use crate::clock::{self, split_epoch, TZ_OFFSET_SECS, WEEK_CN};

/// Credentials are injected at compile time from `.env.local` (git-ignored).
/// An empty SSID means "stay on the P0 build-time anchor".
const WIFI_SSID: &str = match option_env!("WIFI_SSID") {
    Some(s) => s,
    None => "",
};
const WIFI_PASS: &str = match option_env!("WIFI_PASS") {
    Some(s) => s,
    None => "",
};

/// Hardcoded IPs avoid pulling in DNS. Both were verified reachable over
/// UDP 123 from this network (2026-12-01).
const NTP_SERVERS: [Ipv4Addr; 2] = [
    Ipv4Addr::new(203, 107, 6, 88),   // ntp.aliyun.com
    Ipv4Addr::new(119, 28, 183, 184), // cn.pool.ntp.org
];
const NTP_UNIX_OFFSET: u32 = 2_208_988_800; // NTP epoch 1900 -> Unix epoch 1970
const SNTP_RESYNC_SECS: u64 = 30 * 60;
const SNTP_RETRY_SECS: u64 = 30;

/// Statically allocate a value for embassy-net's `&'static mut` resources.
macro_rules! mk_static {
    ($t:ty, $val:expr) => {{
        static STATIC_CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        STATIC_CELL.uninit().write($val)
    }};
}

/// Start the radio unless the build had no credentials.
pub fn start(spawner: &Spawner, wifi: esp_hal::peripherals::WIFI<'static>) {
    if WIFI_SSID.is_empty() || WIFI_PASS.is_empty() {
        println!("P1: no WiFi credentials compiled in -> BUILD_EPOCH fallback");
        return;
    }

    let station = WifiConfig::Station(
        StationConfig::default()
            .with_ssid(WIFI_SSID.try_into().unwrap())
            .with_authentication(AuthenticationMethodConfig::Wpa2Personal(
                WIFI_PASS.try_into().unwrap(),
            )),
    );
    let wifi_interface = Interface::station();
    let controller = WifiController::new(
        wifi,
        ControllerConfig::default().with_initial_config(station),
    )
    .expect("WiFi controller init failed");

    let rng = Rng::new();
    let seed = ((rng.random() as u64) << 32) | rng.random() as u64;
    let (stack, runner) = embassy_net::new(
        wifi_interface,
        embassy_net::Config::dhcpv4(Default::default()),
        // One socket each for DHCP, SNTP, DNS and temperature reporting.
        mk_static!(StackResources<4>, StackResources::<4>::new()),
        seed,
    );

    spawner.spawn(connection(controller).unwrap());
    spawner.spawn(net_task(runner).unwrap());
    spawner.spawn(sntp_task(stack).unwrap());
    crate::temperature::start(spawner, stack);
    println!("P1: WiFi + SNTP tasks started (credentials injected at build time)");
}

#[embassy_executor::task]
async fn connection(mut controller: WifiController<'static>) {
    loop {
        println!("P1: WiFi connecting...");
        match controller.connect_async().await {
            Ok(info) => {
                println!("P1: WiFi connected {:?}", info);
                let _ = controller.wait_for_disconnect_async().await;
                println!("P1: WiFi disconnected, will retry");
            }
            Err(e) => println!("P1: WiFi connect failed {:?}", e),
        }
        Timer::after(EmbassyDuration::from_secs(5)).await;
    }
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) {
    runner.run().await
}

/// Minimal SNTPv4 client: 48-byte UDP request, read the server's transmit
/// timestamp (bytes 40..44), convert NTP(1900) epoch -> Unix(1970) epoch.
/// On success it rewrites the anchor; on failure the clock keeps ticking from
/// the previous anchor (or BUILD_EPOCH before the first sync).
#[embassy_executor::task]
async fn sntp_task(stack: Stack<'static>) {
    let mut rx_meta = [PacketMetadata::EMPTY; 4];
    let mut rx_buffer = [0u8; 128];
    let mut tx_meta = [PacketMetadata::EMPTY; 4];
    let mut tx_buffer = [0u8; 128];

    loop {
        stack.wait_config_up().await;
        if let Some(cfg) = stack.config_v4() {
            println!("P1: DHCP address {:?}", cfg.address);
        }

        let mut synced = false;
        for server in NTP_SERVERS {
            let mut socket = UdpSocket::new(
                stack,
                &mut rx_meta,
                &mut rx_buffer,
                &mut tx_meta,
                &mut tx_buffer,
            );
            if socket.bind(123).is_err() {
                break;
            }
            let mut pkt = [0u8; 48];
            pkt[0] = 0x23; // LI=0, VN=4, Mode=3 (client)
            let reply = async {
                socket.send_to(&pkt, (server, 123)).await.ok()?;
                let (n, _src) = socket.recv_from(&mut pkt).await.ok()?;
                if n < 48 || (pkt[0] & 0x07) != 4 {
                    return None;
                }
                let ntp_sec = u32::from_be_bytes([pkt[40], pkt[41], pkt[42], pkt[43]]);
                if ntp_sec < NTP_UNIX_OFFSET {
                    return None;
                }
                Some((ntp_sec - NTP_UNIX_OFFSET) as u64)
            };
            match with_timeout(EmbassyDuration::from_secs(4), reply).await {
                Ok(Some(utc)) => {
                    // The reply describes "now", not power-on: subtract the
                    // monotonic uptime so the anchor maps to Instant::EPOCH.
                    let uptime = esp_hal::time::Instant::now()
                        .duration_since_epoch()
                        .as_micros()
                        / 1_000_000;
                    clock::set_anchor(utc.saturating_sub(uptime));
                    let local = split_epoch(utc + TZ_OFFSET_SECS);
                    println!(
                        "P1: SNTP ok UTC={} local={:02}.{:02} {:02}:{:02}:{:02} {}",
                        utc,
                        local.month,
                        local.day,
                        local.hour,
                        local.minute,
                        local.second,
                        WEEK_CN[local.weekday as usize]
                    );
                    synced = true;
                    break;
                }
                _ => println!("P1: SNTP timeout {:?}", server),
            }
        }

        let wait = if synced {
            SNTP_RESYNC_SECS
        } else {
            SNTP_RETRY_SECS
        };
        Timer::after(EmbassyDuration::from_secs(wait)).await;
    }
}
