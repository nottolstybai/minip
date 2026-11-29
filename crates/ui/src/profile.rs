//! Профилировщик кадров gpui: куда уходит время кадра.
//!
//! gpui сам замеряет фазы каждого кадра окна. Здесь эти замеры раз в две секунды
//! сводятся в одну строку в stderr: сколько кадров нарисовано и сколько в среднем
//! заняли сборка представлений и запрос раскладки (`layout`), раскладка и подготовка
//! (`prepaint`), отрисовка в сцену (`paint`) и отправка сцены видеокарте (`present`).
//! `busy` — какая доля времени главного потока ушла на всё это вместе.

use std::time::{Duration, Instant};

use gpui_kit::App;
use gpui_kit::profiler::{self, FrameEvent, FrameTimingCollector};

const EVERY: Duration = Duration::from_secs(2);

pub fn start(cx: &mut App) {
    profiler::set_trace_enabled(true);
    cx.spawn(async move |cx| {
        let mut frames = FrameTimingCollector::new();
        let mut since = Instant::now();
        loop {
            cx.background_executor().timer(EVERY).await;
            let (mut drawn, mut presented) = (0u32, 0u32);
            let (mut layout, mut prepaint, mut paint, mut draw, mut present) = (
                Duration::ZERO,
                Duration::ZERO,
                Duration::ZERO,
                Duration::ZERO,
                Duration::ZERO,
            );
            for event in frames.collect_unseen() {
                match event {
                    FrameEvent::Draw(f) => {
                        drawn += 1;
                        layout += f.phases.request_layout;
                        prepaint += f.phases.prepaint;
                        paint += f.phases.paint;
                        draw += f.draw_duration();
                    }
                    FrameEvent::Present(p) => {
                        presented += 1;
                        present += p.present_duration();
                    }
                }
            }
            let elapsed = since.elapsed();
            since = Instant::now();
            let per = |total: Duration, n: u32| total.as_micros() / u128::from(n.max(1));
            eprintln!(
                "frame: drawn={drawn} presented={presented} layout_us={} prepaint_us={} \
                 paint_us={} draw_us={} present_us={} busy={:.2}%",
                per(layout, drawn),
                per(prepaint, drawn),
                per(paint, drawn),
                per(draw, drawn),
                per(present, presented),
                (draw + present).as_secs_f64() / elapsed.as_secs_f64() * 100.0,
            );
        }
    })
    .detach();
}
