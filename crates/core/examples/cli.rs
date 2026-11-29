//! Консольная проверка ядра без интерфейса.
//!
//! cargo run -p minip-core --example cli -- login
//! cargo run -p minip-core --example cli -- me
//! cargo run -p minip-core --example cli -- search кино группа крови
//! cargo run -p minip-core --example cli -- url <track_id>
//! cargo run -p minip-core --example cli -- lyrics <track_id | текст поиска> — текст песни
//! cargo run -p minip-core --example cli -- wave
//! cargo run -p minip-core --example cli -- likes          — сколько лайков, первые 10
//! cargo run -p minip-core --example cli -- playlists      — свои плейлисты
//! cargo run -p minip-core --example cli -- playlist <kind> — треки плейлиста
//! cargo run -p minip-core --example cli -- play [--for 10] [--quiet] кино группа крови
//!   --quiet: только звук, без спектра и вывода — эталон расхода ресурсов на сам звук.
//! cargo run -p minip-core --example cli -- ctl [--for N] [--script "wait 5; n; vol 30"] [wave | текст]
//!   плеер через контроллер ядра — так его водит интерфейс. Команды со stdin или из
//!   --script: t пауза, n/p треки, +/- громкость, vol N, s перемешать, >/< ±10 с,
//!   /текст поиск, цифра — играть результат, w волна, i что сейчас, wait N, q выход,
//!   l лайк, d дизлайк, own свои плейлисты, liked играть «Мне нравится»,
//!   pl N играть плейлист N. Лайк, дизлайк и волна меняют аккаунт по-настоящему.

use std::io::{IsTerminal as _, Write as _};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use minip_core::api::Api;
use minip_core::auth::{self, Poll};
use minip_core::model::Track;
use minip_core::{Error, Result, config};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("login") => login(),
        Some("logout") => {
            config::clear_token();
            println!("вышел");
            Ok(())
        }
        Some("me") => api().and_then(|a| me(&a)),
        Some("lyrics") => api().and_then(|a| lyrics(&a, &args[1..].join(" "))),
        Some("search") => api().and_then(|a| search(&a, &args[1..].join(" "))),
        Some("url") => api().and_then(|a| url(&a, args.get(1).map_or("", String::as_str))),
        Some("wave") => api().and_then(|a| wave(&a)),
        Some("likes") => api().and_then(|a| likes(&a)),
        Some("playlists") => api().and_then(|a| playlists(&a)),
        Some("playlist") => api().and_then(|a| playlist(&a, args.get(1))),
        Some("play") => api().and_then(|a| play(&a, &args[1..])),
        Some("ctl") => ctl::run(&args[1..]),
        _ => {
            eprintln!(
                "команды: login, logout, me, search <текст>, url <id>, wave, likes, playlists, \
                 playlist <kind>, play [--for N] <текст>, \
                 ctl [--for N] [--script …] [wave | текст]"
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
    let t = config::load_token().ok_or_else(|| Error::auth("нет входа: сначала `login`"))?;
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
            Poll::SlowDown => code.interval += Duration::from_secs(5),
            Poll::Pending if started.elapsed() < code.expires_in => continue,
            Poll::Pending => return Err(Error::auth("код истёк, запусти login ещё раз")),
            Poll::Done(token) => {
                config::save_token(&token)?;
                println!("вошёл, токен сохранён в {}", config::dir().display());
                return Ok(());
            }
            Poll::Failed(e) => return Err(Error::auth(e)),
        }
    }
}

fn me(a: &Api) -> Result<()> {
    let acc = a.account()?;
    println!(
        "{} ({}), uid {}, Плюс: {}",
        acc.name,
        acc.login,
        acc.uid,
        plus(acc.has_plus)
    );
    Ok(())
}

fn search(a: &Api, query: &str) -> Result<()> {
    for t in a.search(query)?.iter().take(10) {
        println!(
            "{:>10}  {} — {}  [{}]",
            t.id,
            t.artists_line(),
            t.title,
            clock(Duration::from_millis(t.duration_ms))
        );
    }
    Ok(())
}

fn url(a: &Api, track_id: &str) -> Result<()> {
    let s = a.stream(track_id)?;
    println!("{} {} кбит/с\n{}", s.codec, s.bitrate_kbps, s.url);
    Ok(())
}

/// Запустить волну и попросить ещё пакет.
fn wave(a: &Api) -> Result<()> {
    let b = a.wave_start()?;
    println!("сессия {}, пакет {}", b.session_id, b.batch_id);
    print_batch(&b.tracks);
    let queue: Vec<String> = b.tracks.iter().map(Track::full_id).collect();
    let more = a.wave_more(&b.session_id, &queue)?;
    println!("ещё пакет {}:", more.batch_id);
    print_batch(&more.tracks);
    Ok(())
}

fn likes(a: &Api) -> Result<()> {
    let uid = a.account()?.uid;
    let ids = a.liked_ids(&uid)?;
    let disliked = a.disliked_ids(&uid)?;
    println!("лайков: {}, дизлайков: {}", ids.len(), disliked.len());
    for t in a.tracks(&ids[..ids.len().min(10)])? {
        print_track(&t);
    }
    Ok(())
}

fn playlists(a: &Api) -> Result<()> {
    let uid = a.account()?.uid;
    for p in a.playlists(&uid)? {
        let cover = if p.cover_uri.is_some() {
            ""
        } else {
            ", без обложки"
        };
        println!(
            "{:>6}  {}  ({} треков){cover}",
            p.kind, p.title, p.track_count
        );
    }
    Ok(())
}

fn playlist(a: &Api, kind: Option<&String>) -> Result<()> {
    let kind = kind
        .and_then(|k| k.parse().ok())
        .ok_or_else(|| Error::other("нужен номер плейлиста: playlist <kind>"))?;
    let uid = a.account()?.uid;
    let tracks = a.playlist_tracks(&uid, kind)?;
    println!("треков: {}", tracks.len());
    for t in &tracks {
        print_track(t);
    }
    Ok(())
}

/// Текст песни. `what` — id трека или текст поиска (берётся первый результат).
fn lyrics(a: &Api, what: &str) -> Result<()> {
    let id = if what.chars().all(|c| c.is_ascii_digit()) {
        what.to_string()
    } else {
        let Some(t) = a.search(what)?.into_iter().next() else {
            println!("ничего не нашлось");
            return Ok(());
        };
        println!("{} — {} ({})", t.artists_line(), t.title, t.id);
        t.id
    };
    let Some(l) = a.lyrics(&id)? else {
        println!("текста нет");
        return Ok(());
    };
    println!(
        "{}",
        if l.synced() {
            "с отметками времени"
        } else {
            "без отметок времени"
        }
    );
    for line in &l.lines {
        match line.at {
            Some(at) => println!(
                "{:>2}:{:05.2}  {}",
                at.as_secs() / 60,
                at.as_secs_f32() % 60.0,
                line.text
            ),
            None => println!("{}", line.text),
        }
    }
    Ok(())
}

/// Сыграть первый найденный трек и рисовать спектр в терминале.
fn play(api: &Api, args: &[String]) -> Result<()> {
    let (mut limit, mut quiet, mut words) = (None, false, Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--for" => limit = seconds(it.next()),
            "--quiet" => quiet = true,
            w => words.push(w),
        }
    }
    let query = words.join(" ");
    let track = api
        .search(&query)?
        .into_iter()
        .find(|t| t.available)
        .ok_or_else(|| Error::other("ничего не нашлось"))?;
    let stream = api.stream(&track.id)?;
    println!(
        "▶ {} — {} ({} {} кбит/с)",
        track.artists_line(),
        track.title,
        stream.codec,
        stream.bitrate_kbps
    );

    let player = minip_core::audio::Player::new(|| eprintln!("звук: устройство пропало"))?;
    let t0 = Instant::now();
    let loaded = minip_core::audio::Player::load(&stream.url)?;
    println!("загрузка до старта: {} мс", t0.elapsed().as_millis());
    let (end_tx, end_rx) = std::sync::mpsc::channel();
    player.play(loaded, minip_core::audio::Start::default(), move || {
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

    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let ring = player.samples();
    let mut analysis = minip_core::visual::Analysis::new(48);
    let tty = std::io::stdout().is_terminal();
    let started = Instant::now();
    let mut last_print = Instant::now();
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

fn print_track(t: &Track) {
    println!(
        "{:>20}  {} — {}  [{}]{}",
        t.full_id(),
        t.artists_line(),
        t.title,
        clock(Duration::from_millis(t.duration_ms)),
        if t.available {
            ""
        } else {
            "  недоступен"
        }
    );
}

fn print_batch(tracks: &[Track]) {
    for t in tracks {
        println!("  {}  {} — {}", t.full_id(), t.artists_line(), t.title);
    }
}

/// `м:сс`.
fn clock(d: Duration) -> String {
    format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60)
}

fn plus(has: bool) -> &'static str {
    if has { "есть" } else { "нет" }
}

/// Значение ключа `--for`: секунды.
fn seconds(arg: Option<&String>) -> Option<Duration> {
    arg.and_then(|n| n.parse().ok()).map(Duration::from_secs)
}

/// Плеер через контроллер ядра: тот же цикл, что у интерфейса, только в терминале.
/// Работы — в фоновых потоках, таймеры — свои, медиапанели нет (её изменения печатаются).
mod ctl {
    use std::io::BufRead as _;
    use std::sync::Arc;
    use std::sync::mpsc::{self, RecvTimeoutError, Sender};
    use std::time::{Duration, Instant};

    use minip_core::audio::Player;
    use minip_core::controller::{
        self, Boot, Changes, Command, ConfigStore, Controller, Effects, Input, Notice, Playback,
        Sink, Timer,
    };
    use minip_core::{Result, config};

    use super::{clock, plus, seconds};

    /// Цикл ждёт входов не дольше этого: чтобы вовремя кончить по `--for`.
    const TICK: Duration = Duration::from_millis(500);

    /// Что приходит в цикл: вход контроллеру или просьба терминала.
    enum Ev {
        In(Input),
        Info,
        Quit,
    }

    pub fn run(args: &[String]) -> Result<()> {
        let (mut limit, mut script, mut words) = (None, None, Vec::new());
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--for" => limit = seconds(it.next()),
                "--script" => script = it.next().cloned(),
                w => words.push(w.to_string()),
            }
        }

        let (tx, rx) = mpsc::channel::<Ev>();
        let mut c = new_controller(&tx);

        // Что делать сразу: волна или поиск с игрой первого результата.
        let mut autoplay = false;
        match words.join(" ").trim() {
            "" => {}
            "wave" => c.apply(Input::Cmd(Command::StartWave)),
            q => {
                c.apply(Input::Cmd(Command::SetQuery(q.to_string())));
                c.apply(Input::Cmd(Command::SearchNow));
                autoplay = true;
            }
        }
        read_commands(&tx, script);

        let started = Instant::now();
        let mut fx = Effects::default();
        let mut timers: Vec<(Instant, Timer)> = Vec::new();
        loop {
            c.flush(&mut fx);
            for job in fx.jobs.drain(..) {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(Ev::In(Input::Done(job.run())));
                });
            }
            let now = Instant::now();
            timers.extend(fx.timers.drain(..).map(|(d, t)| (now + d, t)));
            print_log(&mut fx);
            if !fx.changed.is_empty() {
                report(&c, fx.changed);
            }
            if autoplay && fx.changed.contains(Changes::SEARCH) && !c.search().searching {
                autoplay = false;
                if !c.search().results.is_empty() {
                    c.apply(Input::Cmd(Command::PlayResult(0)));
                    continue;
                }
            }
            if limit.is_some_and(|l| started.elapsed() >= l) {
                break;
            }

            let wait = timers
                .iter()
                .map(|(at, _)| *at)
                .min()
                .map_or(TICK, |at| at.saturating_duration_since(Instant::now()))
                .min(TICK);
            match rx.recv_timeout(wait) {
                // Как сделает интерфейс: объяснить, почему перемешивание не сработает.
                Ok(Ev::In(Input::Cmd(Command::ToggleShuffle))) if !c.can_shuffle() => {
                    println!("  волна и так подбирается на ходу — перемешивать нечего");
                }
                Ok(Ev::In(input)) => c.apply(input),
                Ok(Ev::Info) => status(&c),
                Ok(Ev::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            fire_due(&mut c, &mut timers, Instant::now());
        }
        // Громкость и перемешивание сохраняются по таймеру: не потерять их при выходе.
        for (_, t) in timers {
            if matches!(t, Timer::SaveSettings(_)) {
                c.apply(Input::Timer(t));
            }
        }
        c.flush(&mut fx);
        print_log(&mut fx);
        Ok(())
    }

    /// Контроллер с настоящими сетью, звуком и настройками; сигналы звука — в `tx`.
    fn new_controller(tx: &Sender<Ev>) -> Controller {
        let signals = tx.clone();
        let sink: Sink = Arc::new(move |s| {
            let _ = signals.send(Ev::In(Input::Signal(s)));
        });
        let settings = config::load_settings();
        Controller::new(
            Boot {
                token: config::load_token(),
                volume: settings.volume(),
                shuffle: settings.shuffle(),
                visible: true,
                seed: controller::seed(),
                now: minip_core::auth::unix_now(),
            },
            Box::new(ConfigStore::new(settings)),
            Player::new,
            sink,
        )
    }

    /// Команды со stdin и из `--script`, каждые в своём потоке.
    fn read_commands(tx: &Sender<Ev>, script: Option<String>) {
        let commands = tx.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { return };
                if !send(&commands, line.trim()) {
                    return;
                }
            }
        });
        let Some(script) = script else { return };
        let commands = tx.clone();
        std::thread::spawn(move || {
            for step in script.split(';').map(str::trim) {
                match step
                    .strip_prefix("wait ")
                    .and_then(|s| s.parse::<f64>().ok())
                {
                    Some(s) => std::thread::sleep(Duration::from_secs_f64(s)),
                    None if send(&commands, step) => {}
                    None => return,
                }
            }
        });
    }

    /// Отдать контроллеру таймеры, чей срок настал.
    fn fire_due(c: &mut Controller, timers: &mut Vec<(Instant, Timer)>, now: Instant) {
        let mut i = 0;
        while i < timers.len() {
            if timers[i].0 <= now {
                let (_, t) = timers.swap_remove(i);
                c.apply(Input::Timer(t));
            } else {
                i += 1;
            }
        }
    }

    fn print_log(fx: &mut Effects) {
        for e in fx.log.drain(..) {
            eprintln!("  лог: {e}");
        }
    }

    /// Строка терминала → команда. false — выходим.
    fn send(tx: &Sender<Ev>, line: &str) -> bool {
        let cmd = match line {
            "" => return true,
            "q" => {
                let _ = tx.send(Ev::Quit);
                return false;
            }
            "i" => return tx.send(Ev::Info).is_ok(),
            "t" => Command::Toggle,
            "n" => Command::Next,
            "p" => Command::Prev,
            "+" => Command::VolumeBy(0.1),
            "-" => Command::VolumeBy(-0.1),
            "s" => Command::ToggleShuffle,
            ">" => Command::SeekBy(10),
            "<" => Command::SeekBy(-10),
            "w" => Command::StartWave,
            "l" => Command::ToggleLike,
            "d" => Command::Dislike,
            "own" => Command::LoadOwn,
            "liked" => Command::PlayLiked,
            l if l.starts_with("pl ") => match l[3..].trim().parse::<usize>() {
                Ok(n) if n > 0 => Command::PlayPlaylist(n - 1),
                _ => return true,
            },
            l if l.starts_with("vol ") => match l[4..].trim().parse::<f32>() {
                Ok(v) => Command::SetVolume(v / 100.0),
                Err(_) => return true,
            },
            l if l.starts_with('/') => {
                let _ = tx.send(Ev::In(Input::Cmd(Command::SetQuery(l[1..].to_string()))));
                Command::SearchNow
            }
            l => match l.parse::<usize>() {
                Ok(n) if n > 0 => Command::PlayResult(n - 1),
                _ => {
                    eprintln!("  не понял «{l}»");
                    return true;
                }
            },
        };
        tx.send(Ev::In(Input::Cmd(cmd))).is_ok()
    }

    fn status(c: &Controller) {
        let state = match c.playback() {
            Playback::Idle => "тишина",
            Playback::Loading => "грузится",
            Playback::Playing => "играет",
            Playback::Paused => "пауза",
        };
        let Some(t) = c.current() else {
            println!("{state}");
            return;
        };
        let source = match c.queue().source() {
            Some(controller::Source::Wave) => " · Моя волна".to_string(),
            Some(controller::Source::Search { query }) => format!(" · поиск «{query}»"),
            Some(controller::Source::Liked) => " · Мне нравится".to_string(),
            Some(controller::Source::Playlist { title, .. }) => format!(" · {title}"),
            None => String::new(),
        };
        println!(
            "{state}: {} — {} [{} / {}]{source}",
            t.artists_line(),
            t.title,
            clock(c.position()),
            clock(Duration::from_millis(t.duration_ms)),
        );
    }

    /// Напечатать то, что изменилось: так интерфейс решает, что перерисовать.
    fn report(c: &Controller, changed: Changes) {
        if changed.intersects(Changes::AUTH | Changes::LOGIN) && !c.signed_in() {
            let login = c.login();
            match &login.code {
                Some(code) => println!(
                    "вход: открой {} и введи код {}",
                    code.verification_url, code.user_code
                ),
                None if login.failed => println!("вход: код получить не вышло"),
                None => {}
            }
        }
        if changed.contains(Changes::AUTH) && c.signed_in() {
            println!("вход выполнен");
        }
        if changed.contains(Changes::ACCOUNT)
            && let Some(a) = c.account()
        {
            println!("аккаунт: {}, Плюс: {}", a.name, plus(a.has_plus));
        }
        if changed.contains(Changes::WAVE) && c.wave_starting() {
            println!("волна запускается…");
        }
        if changed.contains(Changes::SEARCH) && !c.search().searching {
            for (i, t) in c.search().results.iter().take(9).enumerate() {
                println!("  {}. {} — {}", i + 1, t.artists_line(), t.title);
            }
        }
        if changed.intersects(Changes::PLAYBACK | Changes::QUEUE) {
            status(c);
        }
        if changed.contains(Changes::LIKES) {
            let heart = c.current().map_or("", |t| {
                if c.is_liked(t) {
                    ", текущий — ♥"
                } else if c.is_disliked(t) {
                    ", текущий — дизлайк"
                } else {
                    ""
                }
            });
            println!("лайков: {}{heart}", c.liked_count());
        }
        if changed.contains(Changes::OWN) {
            let own = c.own();
            if own.loading {
                println!("плейлисты грузятся…");
            } else if own.failed {
                println!("плейлисты не загрузились");
            } else {
                for (i, p) in own.playlists.iter().enumerate() {
                    println!("  pl {}. {} ({} треков)", i + 1, p.title, p.track_count);
                }
            }
        }
        if changed.contains(Changes::VOLUME) {
            println!("громкость {:.0}%", c.volume() * 100.0);
        }
        if changed.contains(Changes::SHUFFLE) {
            println!("перемешивание {}", if c.shuffle() { "вкл" } else { "выкл" });
        }
        if changed.contains(Changes::NOTICE)
            && let Some(n) = c.notice()
        {
            let text = match n {
                Notice::TrackFailed => "трек не загрузился".to_string(),
                Notice::Empty => "пусто".to_string(),
                Notice::Failed(kind) => format!("не вышло: {kind:?}"),
            };
            println!("! {text}");
        }
        if changed.contains(Changes::DEVICE) {
            println!("звуковое устройство открыто");
        }
        if changed.intersects(Changes::MEDIA_TRACK | Changes::MEDIA_PLAYBACK) {
            match c.media() {
                Some(m) => println!(
                    "  [медиапанель] {} · {} · {}",
                    m.track.title,
                    if m.playing {
                        "играет"
                    } else {
                        "пауза"
                    },
                    clock(m.position)
                ),
                None => println!("  [медиапанель] пусто"),
            }
        }
    }
}
