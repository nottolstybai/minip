# API Яндекс Музыки: коллекция

Лайки, дизлайки, «Мне нравится», свои плейлисты и отзывы «Моей волне». Официальной
документации нет: адреса сверены с открытой реализацией
[MarshalX/yandex-music-api](https://github.com/MarshalX/yandex-music-api) (как справочник)
и, где это только чтение, проверены на живом API 2026-11-29 (`examples/cli.rs`:
`likes`, `playlists`, `playlist <kind>`). Код — `crates/core/src/api.rs`.

Общее: база `https://api.music.yandex.net`, заголовок `Authorization: OAuth <токен>`,
ответ — `{"invocationInfo": …, "result": …}`, ядро берёт `result`. Методы коллекции
ходят с `X-Yandex-Music-Client: YandexMusicAndroid/…`, отзывы волне — с заголовками
десктопного клиента, как и сами сессии волны. `uid` — из `/account/status`.

## Чтение (проверено вживую)

| Метод ядра | Запрос | Ответ (`result`) |
|---|---|---|
| `liked_ids(uid)` | `GET /users/{uid}/likes/tracks` | `{"library": {"uid", "revision", "playlistUuid", "tracks": [{"id", "albumId", "timestamp"}]}}`, от новых к старым |
| `disliked_ids(uid)` | `GET /users/{uid}/dislikes/tracks` | то же |
| `tracks(ids)` | `POST /tracks`, форма `track-ids=1:10,2:20`, `with-positions=false` | массив треков (как в поиске) |
| `playlists(uid)` | `GET /users/{uid}/playlists/list` | массив плейлистов без треков: `kind`, `title`, `trackCount`, `cover`, `ogImage`… |
| `playlist_tracks(uid, kind)` | `GET /users/{uid}/playlists/{kind}?rich-tracks=true` | плейлист с `tracks: [{"id", "originalIndex", "timestamp", "track": {…}}]` и `pager` |

Подробности:

- `id` и `albumId` приходят то строкой, то числом. У трека без альбома
  (бывает у недоступных) полный id — просто `id`.
- `/tracks` принимает полные id («трек:альбом») через запятую и отвечает треками
  с простыми id в своём порядке; ядро раскладывает их в порядке запроса. Чего
  сервер не вернул, того в ответе нет. Просим пачками по 250
  (`TRACKS_PER_REQUEST`): предел сервера не известен, 178 за раз проходят.
- Недоступные треки (`available: false`, `durationMs: null`, `albums: []`)
  в ответах есть — ядро их оставляет, отфильтровывает контроллер.
- Обложка плейлиста: `cover.type = "pic"` → `cover.uri`; `"mosaic"` → `cover.itemsUri`
  (берём первую); у пустого — `{"error": "cover doesn't exist"}`, тогда `ogImage`
  (бывает пустой строкой).
- Строка плейлиста может прийти без `track` (только `id`, `albumId`) — такие ядро
  дозапрашивает через `/tracks`. С `rich-tracks=true` у проверенных плейлистов
  (до 188 треков) все строки были полными.
- Сам «Мне нравится» — тоже плейлист (`kind = 3`), но в `/playlists/list` его нет.
  Ядро берёт лайки из `likes/tracks`: там порядок лайков, а у плейлиста — свой.
- Плейлист с несуществующим `kind` — HTTP 404 с пустым сообщением.

### Текст песни (проверено вживую, 2026-11-29)

`Api::lyrics(track_id)`: `GET /tracks/{id}/lyrics?format=LRC|TEXT&timeStamp={ts}&sign={sign}`,
где `ts` — секунды Unix, а `sign` — HMAC-SHA256 от `{id}{ts}` тем же ключом, что
у `get-file-info`, в base64 целиком (с `=`). `id` — простой, без альбома. Ответ:
`{"downloadUrl", "lyricId", "externalLyricId", "writers", "major"}`; сам текст —
простым GET по `downloadUrl`, без токена. LRC — строки `[мм:сс.сс] текст`, пустая
строка с отметкой — проигрыш. У трека без слов (инструментал) — HTTP 404 на оба
формата. Ядро просит сначала LRC, потом TEXT. Справочно: клиент
[yamusic-rs](https://github.com/SpolzerMod/yamusic-rs) повторяет запросы десктопного
приложения.

## Запись (на живом API не вызывалось)

| Метод ядра | Запрос | Ответ (`result`) |
|---|---|---|
| `like(uid, track, true)` | `POST /users/{uid}/likes/tracks/add-multiple`, форма `track-ids=<трек:альбом>` | `{"revision": N}` |
| `like(uid, track, false)` | `POST /users/{uid}/likes/tracks/remove`, та же форма | `{"revision": N}` |
| `dislike(uid, track, on)` | `POST /users/{uid}/dislikes/tracks/add-multiple` или `/remove` | `{"revision": N}` |
| `wave_feedback(session, batch, event)` | `POST /rotor/session/{session}/feedback`, JSON ниже | ожидаем `"ok"`; тело ответа не разбирается |

Ответ лайка без `revision` ядро считает ошибкой.

Тело отзыва:

```json
{
  "event": {
    "type": "skip",
    "timestamp": "2026-11-29T12:00:00.000Z",
    "trackId": "12345678:7654321",
    "totalPlayedSeconds": 42.3
  },
  "batchId": "<batchId пакета, в котором пришёл трек>"
}
```

| `WaveEvent` | `type` | `totalPlayedSeconds` |
|---|---|---|
| `Started` | `trackStarted` | нет |
| `Finished` | `trackFinished` | длительность трека |
| `Skipped` | `skip` | сколько прозвучало |
| `Liked` / `Unliked` | `like` / `unlike` | нет |
| `Disliked` | `dislike` | сколько прозвучало |

`timestamp` обязателен, ставится при отправке. По описанию в MarshalX, события
`like`/`dislike` влияют только на подбор волны и коллекцию не меняют — поэтому
лайк в волне — это два запроса: в коллекцию и отзыв.

## Что осталось непонятным

- **Запись не проверена.** Нужен живой аккаунт и согласие владельца:
  1. `like` / `dislike` (поставить и снять) — ответ с `revision`, трек появляется
     и пропадает в `likes/tracks` / `dislikes/tracks`;
  2. убирает ли сервер лайк сам при дизлайке (и наоборот). Ядро не полагается
     на это и снимает противоположную отметку явным запросом;
  3. `wave_feedback` — что сервер отвечает (`"ok"`?), принимает ли тело без поля
     `from` (официальный клиент, видимо, шлёт что-то вроде
     `radio-mobile-user-onyourwave`; у десктопа значение не знаем) и влияет ли отзыв
     на следующий пакет (после пары дизлайков подряд волна должна сменить подбор);
  4. нужен ли `radioStarted` в начале сессии — ядро его не шлёт.
- **Большие плейлисты.** В ответе есть `pager {page, perPage, total}`; без параметров
  сервер отдал все 188 треков, а `page=1&pageSize=50` — вторые 50. Есть ли верхний
  предел без `pageSize` (например, на тысячах треков), не проверено; ядро читает
  одну страницу.
- `total` в `pager` и `trackCount` бывают на один больше, чем пришло строк (188 и 187
  у «Мне нравится»): видимо, считаются и скрытые треки.
- Предел длины `track-ids` у `/tracks` не известен (отсюда пачки по 250).
