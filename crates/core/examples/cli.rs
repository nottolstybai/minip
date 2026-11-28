//! Консольная проверка ядра без интерфейса.
//!
//! cargo run -p yminip-core --example cli -- login
//! cargo run -p yminip-core --example cli -- me
//! cargo run -p yminip-core --example cli -- search кино группа крови
//! cargo run -p yminip-core --example cli -- url <track_id>
//! cargo run -p yminip-core --example cli -- wave
//! cargo wrun -p yminip-core --example cli -- play [--for 10] [--quiet] кино группа крови
//!   --quiet: только звук, без спектра и вывода — эталон расхода ресурсов на сам звук.

use std::io::{IsTerminal as _, Write as _};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use yminip_core::api::Api;
use yminip_core::auth::{self, Poll};
use yminip_core::{Result, config};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("login") => login(),
        Some("logout") => {
            config::clear_token();
            println!("вышел");
            Ok(())
        }
        Some("me") => api().and_then(|a| {
            let acc = a.account()?;
            println!(
                "{} ({}), uid {}, Плюс: {}",
                acc.name,
                acc.login,
                acc.uid,
                if acc.has_plus { "есть" } else { "нет" }
            );
            Ok(())
        }),
        Some("search") => api().and_then(|a| {
            for t in a.search(&args[1..].join(" "))?.iter().take(10) {
                println!(
                    "{:>10}  {} — {}  [{}:{:02}]",
                    t.id,
                    t.artists_line(),
                    t.title,
                    t.duration_ms / 60000,
                    t.duration_ms / 1000 % 60
                );
            }
            Ok(())
        }),
        Some("url") => api().and_then(|a| {
            let s = a.stream(args.get(1).map(String::as_str).unwrap_or_default())?;
            println!("{} {} кбит/с\n{}", s.codec, s.bitrate_kbps, s.url);
            Ok(())
        }),
        Some("wave") => api().and_then(|a| {
            let b = a.wave_start()?;
            println!("сессия {}, пакет {}", b.session_id, b.batch_id);
            for t in &b.tracks {
                println!("  {}  {} — {}", t.full_id(), t.artists_line(), t.title);
            }
            let queue: Vec<String> = b.tracks.iter().map(|t| t.full_id()).collect();
            let more = a.wave_more(&b.session_id, &queue)?;
            println!("ещё пакет {}:", more.batch_id);
            for t in &more.tracks {
                println!("  {}  {} — {}", t.full_id(), t.artists_line(), t.title);
            }
            Ok(())
        }),
        Some("play") => api().and_then(|a| play(&a, &args[1..])),
        _ => {
            eprintln!(
                "команды: login, logout, me, search <текст>, url <id>, wave, play [--for N] <текст>"
            );
            return ExitCode::from(2);
        }
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ошибка: {e}");
            ExitCode::FAILURE
        }
    }
}

fn api() -> Result<Api> {
    let t = config::load_token()
        .ok_or_else(|| yminip_core::Error::auth("нет входа: сначала `login`"))?;
    Ok(Api::new(t.access))
}

fn login() -> Result<()> {
    let mut code = auth::request_code()?;
    println!(
        "Открой {} и введи код: {}",
        code.verification_url, code.user_code
    );
    let started = Instant::now();
    loop {
        std::thread::sleep(code.interval);
        match auth::poll(&code) {
            Poll::SlowDown => code.interval += std::time::Duration::from_secs(5),
            Poll::Pending if started.elapsed() < code.expires_in => continue,
            Poll::Pending => {
                return Err(yminip_core::Error::auth("код истёк, запусти login ещё раз"));
            }
            Poll::Done(token) => {
                config::save_token(&token)?;
                println!("вошёл, токен сохранён в {}", config::dir().display());
                return Ok(());
            }
            Poll::Failed(e) => return Err(yminip_core::Error::auth(e)),
        }
    }
}

/// Сыграть первый найденный трек и рисовать спектр в терминале.
fn play(api: &Api, args: &[String]) -> Result<()> {
    let (mut limit, mut quiet, mut words) = (None, false, Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--for" => {
                limit = it
                    .next()
                    .and_then(|n| n.parse().ok())
                    .map(Duration::from_secs)
            }
            "--quiet" => quiet = true,
            w => words.push(w),
        }
    }
    let query = words.join(" ");
    let track = api
        .search(&query)?
        .into_iter()
        .find(|t| t.available)
        .ok_or_else(|| yminip_core::Error::other("ничего не нашлось"))?;
    let stream = api.stream(&track.id)?;
    println!(
        "▶ {} — {} ({} {} кбит/с)",
        track.artists_line(),
        track.title,
        stream.codec,
        stream.bitrate_kbps
    );

    let player = yminip_core::audio::Player::new(|| eprintln!("звук: устройство пропало"))?;
    let t0 = Instant::now();
    let loaded = yminip_core::audio::Player::load(&stream.url)?;
    println!("загрузка до старта: {} мс", t0.elapsed().as_millis());
    let (end_tx, end_rx) = std::sync::mpsc::channel();
    player.play(loaded, yminip_core::audio::Start::default(), move || {
        let _ = end_tx.send(());
    })?;
    if quiet {
        player.set_analysis(false);
        let _ = match limit {
            Some(l) => end_rx.recv_timeout(l).ok(),
            None => end_rx.recv().ok(),
        };
        return Ok(());
    }

    let ring = player.samples();
    let mut analysis = yminip_core::visual::Analysis::new(48);
    let tty = std::io::stdout().is_terminal();
    let started = Instant::now();
    let mut last_print = Instant::now();
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    loop {
        std::thread::sleep(Duration::from_millis(16));
        analysis.update(Some(ring), Instant::now());
        let bars: String = analysis
            .bars()
            .iter()
            .map(|v| BLOCKS[((v * 7.99) as usize).min(7)])
            .collect();
        let pos = player.position();
        let line = format!("{:02}:{:02} {bars}", pos.as_secs() / 60, pos.as_secs() % 60);
        if tty {
            print!("\r{line}");
            let _ = std::io::stdout().flush();
        } else if last_print.elapsed() >= Duration::from_secs(1) {
            println!("{line}");
            last_print = Instant::now();
        }
        if end_rx.try_recv().is_ok() || limit.is_some_and(|l| started.elapsed() >= l) {
            break;
        }
    }
    println!();
    Ok(())
}
