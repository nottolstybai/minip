//! Вход по коду устройства, его продление и аккаунт.

use crate::api::Api;
use crate::auth::{DeviceCode, Poll};
use crate::config::SavedToken;
use crate::model::Account;
use crate::{Error, ErrorKind, Result};

use super::{Audio, Changes, Controller, Job, Login, RefreshToken, SLOW_DOWN, Timer};

impl<A: Audio> Controller<A> {
    /// Новый код входа: ответы и таймеры прошлого больше не нужны.
    pub(super) fn request_code(&mut self) {
        self.login_seq += 1;
        // «Вход истёк» остаётся на экране, пока не войдут.
        self.login = Login {
            expired: self.login.expired,
            ..Login::default()
        };
        self.job(Job::RequestCode {
            seq: self.login_seq,
        });
        self.mark(Changes::LOGIN);
    }

    /// Ответ или таймер прошлого кода — или уже вошли: не нужен.
    fn login_stale(&self, seq: u64) -> bool {
        seq != self.login_seq || self.api.is_some()
    }

    pub(super) fn code_ready(&mut self, seq: u64, res: Result<DeviceCode>) {
        if self.login_stale(seq) {
            return;
        }
        match res {
            Ok(code) => {
                self.after(code.expires_in, Timer::CodeExpired(seq));
                self.after(code.interval, Timer::Poll(seq));
                self.login.code = Some(code);
                // В буфер обмена — только если окно видно: скрытое окно не должно
                // подменять то, что человек скопировал в другой программе.
                if self.visible {
                    self.mark(Changes::CODE_ISSUED);
                }
            }
            Err(e) => {
                self.log(e);
                self.login.failed = true;
            }
        }
        self.mark(Changes::LOGIN);
    }

    pub(super) fn poll_due(&mut self, seq: u64) {
        if self.login_stale(seq) {
            return;
        }
        let Some(code) = &self.login.code else {
            return;
        };
        // Окно со входом спрятали: не спрашиваем сервер и не берём новые коды.
        // Новый код возьмём, когда окно покажут.
        if !self.visible {
            self.drop_code();
            return;
        }
        let code = code.clone();
        self.job(Job::Poll { seq, code });
    }

    pub(super) fn polled(&mut self, seq: u64, p: Poll) {
        if self.login_stale(seq) {
            return;
        }
        // Окно спрятали, пока ждали ответ: опрос прекращаем, но состоявшийся вход
        // принимаем.
        if !self.visible && !matches!(p, Poll::Done(_)) {
            self.drop_code();
            return;
        }
        match p {
            Poll::SlowDown => {
                if let Some(code) = &mut self.login.code {
                    code.interval += SLOW_DOWN;
                }
                self.poll_later(seq);
            }
            Poll::Pending => self.poll_later(seq),
            Poll::Done(token) => {
                if let Err(e) = self.store.save_token(&token) {
                    self.log(e);
                }
                self.refresh = token.refresh;
                self.api = Some(Api::new(token.access));
                self.api_seq += 1;
                self.login = Login::default();
                self.mark(Changes::AUTH | Changes::LOGIN);
                self.fetch_account();
            }
            Poll::Failed(msg) => {
                self.log(Error::auth(format!("вход: {msg}")));
                self.login.failed = true;
                self.mark(Changes::LOGIN);
            }
        }
    }

    /// Спросить сервер снова через интервал кода.
    fn poll_later(&mut self, seq: u64) {
        if let Some(code) = &self.login.code {
            let interval = code.interval;
            self.after(interval, Timer::Poll(seq));
        }
    }

    /// Код истёк, а его так и не ввели: молча берём новый (скрытое окно — при показе).
    pub(super) fn code_expired(&mut self, seq: u64) {
        if self.login_stale(seq) || self.login.code.is_none() {
            return;
        }
        if self.visible {
            self.request_code();
        } else {
            self.drop_code();
        }
    }

    /// Забыть код: новый возьмём, когда окно покажут.
    fn drop_code(&mut self) {
        self.login.code = None;
        self.mark(Changes::LOGIN);
    }

    /// Продлить вход по refresh-токену. Один запрос за раз: отказы, пришедшие, пока
    /// он идёт, ждут его.
    pub(super) fn renew(&mut self) {
        if self.renewing {
            return;
        }
        let Some(refresh) = &self.refresh else {
            return;
        };
        let job = Job::Renew {
            seq: self.api_seq,
            refresh: RefreshToken(refresh.clone()),
        };
        self.renewing = true;
        self.job(job);
    }

    pub(super) fn renewed(&mut self, seq: u64, res: Result<SavedToken>) {
        if seq != self.api_seq || self.api.is_none() {
            return;
        }
        self.renewing = false;
        match res {
            Ok(token) => {
                // Сервер может не прислать новый refresh-токен: тогда годится старый.
                let token = SavedToken {
                    refresh: token.refresh.or_else(|| self.refresh.take()),
                    ..token
                };
                if let Err(e) = self.store.save_token(&token) {
                    self.log(e);
                }
                self.refresh = token.refresh;
                // Аккаунт тот же: ответы на старый токен, что ещё в пути, годятся,
                // поэтому номер входа не растёт.
                self.api = Some(Api::new(token.access));
                if self.account.is_none() {
                    self.fetch_account();
                }
            }
            // Продлить не дали: только войти заново.
            Err(e) if e.kind == ErrorKind::Auth => {
                self.log(e);
                self.logout(true);
            }
            // Нет сети: продлим при следующем отказе сервера.
            Err(e) => self.fail(e),
        }
    }

    pub(super) fn fetch_account(&mut self) {
        if let Some(api) = &self.api {
            let job = Job::Account {
                seq: self.api_seq,
                api: api.clone(),
            };
            self.job(job);
        }
    }

    pub(super) fn account_ready(&mut self, seq: u64, res: Result<Account>) {
        if seq != self.api_seq || self.api.is_none() {
            return;
        }
        match res {
            Ok(account) => {
                self.account = Some(account);
                self.mark(Changes::ACCOUNT);
                // uid известен только теперь: лайки (для сердца у трека) и плейлисты,
                // если их уже просили.
                self.fetch_ratings();
                if self.own.loading {
                    self.fetch_own();
                }
            }
            Err(e) if e.kind == ErrorKind::Auth => self.fail(e),
            // Без имени и Плюса плеер работает дальше: только в лог.
            Err(e) => {
                self.log(e);
                // Плейлисты ждали uid — не дождутся.
                if self.own.loading {
                    self.own.loading = false;
                    self.own.failed = true;
                    self.mark(Changes::OWN);
                }
            }
        }
    }
}
