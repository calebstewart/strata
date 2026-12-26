use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex as StdMutex;

use serde_json::json;
use tokio::sync::mpsc;

use super::fetch::Fetcher;
use super::forecast::{self, Reading};
use super::*;

/// 2026-12-25 00:00 UTC, in seconds: the day an answer starts on.
const DAY0: i64 = 1_798_156_800;
const H: i64 = 3600 * 1000;
const MIN: i64 = 60 * 1000;

/// An answer in Open-Meteo's shape (`timeformat=unixtime`): 48 hours from
/// DAY0, overcast and dry but for rain (code 61) at 14:00 and 15:00, and a
/// 60 % chance at 03:00 the next day; two days.
fn answer() -> String {
    let n = 48;
    let time: Vec<i64> = (0..n).map(|i| DAY0 + i * 3600).collect();
    let temp: Vec<f64> = (0..n).map(|i| 1.0 + i as f64 / 10.0).collect();
    let code: Vec<i64> = (0..n)
        .map(|i| if i == 14 || i == 15 { 61 } else { 3 })
        .collect();
    let prob: Vec<i64> = (0..n).map(|i| if i == 27 { 60 } else { 10 }).collect();
    let is_day: Vec<i64> = (0..n)
        .map(|i| i64::from((8..16).contains(&(i % 24))))
        .collect();
    json!({
        "latitude": 51.49288, "longitude": -0.102874756,
        "utc_offset_seconds": 0, "timezone": "Europe/London",
        "current_units": {"time": "unixtime", "temperature_2m": "°C"},
        "current": {"time": DAY0 + 9 * 3600, "interval": 900, "temperature_2m": 4.14, "weather_code": 2, "is_day": 1},
        "hourly": {"time": time, "temperature_2m": temp, "weather_code": code,
                   "precipitation_probability": prob, "is_day": is_day},
        "daily": {"time": [DAY0, DAY0 + 86400], "temperature_2m_max": [7.0, 9.5], "temperature_2m_min": [1.2, 0.4]}
    })
    .to_string()
}

struct Fake {
    answers: StdMutex<Vec<Result<String, String>>>,
    urls: StdMutex<Vec<String>>,
}

impl Fake {
    fn new(answers: Vec<Result<String, String>>) -> Arc<Self> {
        Arc::new(Self {
            answers: StdMutex::new(answers),
            urls: StdMutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> usize {
        self.urls.lock().unwrap().len()
    }
}

struct Shared(Arc<Fake>);

impl Fetcher for Shared {
    fn get<'a>(
        &'a self,
        url: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send + 'a>>
    {
        self.0.urls.lock().unwrap().push(url.to_owned());
        let mut answers = self.0.answers.lock().unwrap();
        let next = if answers.is_empty() {
            Err("no answer".to_owned())
        } else {
            answers.remove(0)
        };
        Box::pin(async move { next })
    }
}

struct Setup {
    hub: Arc<StateHub>,
    fake: Arc<Fake>,
    now: Arc<AtomicI64>,
    weather: Arc<Weather>,
}

const LONDON: LocationConfig = LocationConfig {
    latitude: 51.5072,
    longitude: -0.1276,
};

fn setup(
    location: Option<LocationConfig>,
    answers: Vec<Result<String, String>>,
    store: Option<Store>,
) -> Setup {
    setup_with(location, false, answers, store)
}

fn setup_with(
    location: Option<LocationConfig>,
    geoclue: bool,
    answers: Vec<Result<String, String>>,
    store: Option<Store>,
) -> Setup {
    let hub = Arc::new(StateHub::new());
    let fake = Fake::new(answers);
    let now = Arc::new(AtomicI64::new(DAY0 * 1000 + 9 * H + 42 * MIN));
    let clock = now.clone();
    let weather = Weather::new(
        hub.clone(),
        location,
        geoclue,
        Units::Metric,
        Parts {
            fetcher: Box::new(Shared(fake.clone())),
            store,
            clock: Arc::new(move || clock.load(Ordering::SeqCst)),
        },
    );
    Setup {
        hub,
        fake,
        now,
        weather,
    }
}

fn part(s: &Setup) -> Value {
    s.hub.snapshot().to_json(Some(&[PART.to_owned()]))["state"][PART].clone()
}

fn live_peer() -> Arc<Peer> {
    let (tx, rx) = mpsc::channel(1);
    // Kept open for the test's length.
    std::mem::forget(rx);
    Arc::new(Peer::new(tx))
}

// ---- The request ----

#[test]
fn coordinates_are_rounded_to_a_tenth() {
    assert_eq!(forecast::round(51.5072, -0.1276), Some((51.5, -0.1)));
    assert_eq!(forecast::round(-33.8688, 151.2093), Some((-33.9, 151.2)));
    assert_eq!(forecast::round(0.04, -0.04), Some((0.0, 0.0)));
    assert_eq!(forecast::round(91.0, 0.0), None);
    assert_eq!(forecast::round(f64::NAN, 0.0), None);
}

#[test]
fn the_request_names_only_the_rounded_place_and_the_unit() {
    let url = forecast::url((51.5, 0.0), Units::Metric);
    assert_eq!(
        url,
        "https://api.open-meteo.com/v1/forecast?latitude=51.5&longitude=0.0\
         &current=temperature_2m,weather_code,is_day\
         &hourly=temperature_2m,weather_code,precipitation_probability,is_day\
         &daily=temperature_2m_max,temperature_2m_min\
         &forecast_days=2&timezone=auto&timeformat=unixtime"
    );
    assert!(forecast::url((51.5, -0.1), Units::Imperial)
        .ends_with("&longitude=-0.1&current=temperature_2m,weather_code,is_day&hourly=temperature_2m,weather_code,precipitation_probability,is_day&daily=temperature_2m_max,temperature_2m_min&forecast_days=2&timezone=auto&timeformat=unixtime&temperature_unit=fahrenheit"));
}

// ---- Reading an answer ----

#[test]
fn reads_an_answer() {
    let r = forecast::parse(&answer(), 5, (51.5, -0.1), Units::Metric).unwrap();
    assert_eq!(r.now.temp, 4.1);
    assert_eq!(r.now.code, 2);
    assert!(r.now.is_day);
    assert_eq!(r.hours.len(), 48);
    assert_eq!(r.hours[0].at, DAY0 * 1000);
    assert!(r.hours[14].rain && r.hours[15].rain && r.hours[27].rain);
    assert!(!r.hours[13].rain);
    assert!(!r.hours[0].is_day && r.hours[9].is_day);
    assert_eq!(r.days.len(), 2);
    assert_eq!(r.days[0].date, "2026-12-25");
    assert_eq!((r.days[0].high, r.days[0].low), (7.0, 1.2));
}

#[test]
fn hours_with_a_value_missing_are_left_out() {
    let mut a: Value = serde_json::from_str(&answer()).unwrap();
    a["hourly"]["temperature_2m"][3] = Value::Null;
    a["hourly"]["weather_code"][4] = json!(1000);
    a["hourly"]["precipitation_probability"][5] = Value::Null;
    a["daily"]["temperature_2m_max"][1] = Value::Null;
    let r = forecast::parse(&a.to_string(), 5, (51.5, -0.1), Units::Metric).unwrap();
    assert_eq!(r.hours.len(), 46);
    assert_eq!(r.days.len(), 1);
}

#[test]
fn drizzle_alone_is_not_rain() {
    let mut a: Value = serde_json::from_str(&answer()).unwrap();
    a["hourly"]["weather_code"][10] = json!(53);
    a["hourly"]["weather_code"][11] = json!(53);
    a["hourly"]["precipitation_probability"][11] = json!(50);
    a["hourly"]["weather_code"][12] = json!(71);
    let r = forecast::parse(&a.to_string(), 5, (51.5, -0.1), Units::Metric).unwrap();
    assert!(!r.hours[10].rain);
    assert!(r.hours[11].rain, "50 % counts");
    assert!(r.hours[12].rain, "snow counts");
}

#[test]
fn anything_else_is_refused() {
    for text in ["", "{}", "[1]", r#"{"error": true, "reason": "bad"}"#] {
        assert!(forecast::parse(text, 5, (0.0, 0.0), Units::Metric).is_err());
    }
}

// ---- The part ----

fn reading() -> Reading {
    forecast::parse(
        &answer(),
        DAY0 * 1000 + 9 * H + 30 * MIN,
        (51.5, -0.1),
        Units::Metric,
    )
    .unwrap()
}

#[test]
fn the_part_starts_at_the_current_hour() {
    let p = forecast::render(
        Some(&reading()),
        Units::Metric,
        None,
        DAY0 * 1000 + 9 * H + 42 * MIN,
    );
    assert_eq!(p["at"], json!(DAY0 * 1000 + 9 * H + 30 * MIN));
    assert_eq!(p["units"], "metric");
    assert_eq!(p["now"], json!({"temp": 4.1, "code": 2, "isDay": true}));
    assert_eq!(
        p["today"],
        json!({"date": "2026-12-25", "high": 7.0, "low": 1.2})
    );
    assert_eq!(p["hours"][0]["at"], json!(DAY0 * 1000 + 9 * H));
    assert_eq!(p["hours"].as_array().unwrap().len(), 39);
    assert_eq!(p["rainFrom"], json!(DAY0 * 1000 + 14 * H));
    assert_eq!(p["error"], Value::Null);
}

#[test]
fn rain_is_looked_for_twelve_hours_ahead() {
    let r = reading();
    // 14:30: raining now (the current hour's start).
    let p = forecast::render(
        Some(&r),
        Units::Metric,
        None,
        DAY0 * 1000 + 14 * H + 30 * MIN,
    );
    assert_eq!(p["rainFrom"], json!(DAY0 * 1000 + 14 * H));
    // 16:00: the 60 % at 03:00 tomorrow is 11 hours off.
    let p = forecast::render(Some(&r), Units::Metric, None, DAY0 * 1000 + 16 * H);
    assert_eq!(p["rainFrom"], json!(DAY0 * 1000 + 27 * H));
    // Just past 15:00: still raining.
    let p = forecast::render(Some(&r), Units::Metric, None, DAY0 * 1000 + 15 * H + 1);
    assert_eq!(p["rainFrom"], json!(DAY0 * 1000 + 15 * H));
    let p = forecast::render(Some(&r), Units::Metric, None, DAY0 * 1000 + 28 * H);
    assert_eq!(p["rainFrom"], Value::Null);
}

#[test]
fn a_new_day_shows_its_own_high_and_low() {
    let r = reading();
    let p = forecast::render(
        Some(&r),
        Units::Metric,
        Some("offline"),
        DAY0 * 1000 + 30 * H,
    );
    assert_eq!(
        p["today"],
        json!({"date": "2026-12-26", "high": 9.5, "low": 0.4})
    );
    assert_eq!(p["error"], "offline");
    // Past the forecast: no day, no hours.
    let p = forecast::render(Some(&r), Units::Metric, None, DAY0 * 1000 + 50 * H);
    assert_eq!(p["today"], Value::Null);
    assert_eq!(p["hours"], json!([]));
}

#[test]
fn without_a_reading_the_part_says_why() {
    let p = forecast::render(
        None,
        Units::Imperial,
        Some("cannot reach Open-Meteo (offline?)"),
        0,
    );
    assert_eq!(p["at"], Value::Null);
    assert_eq!(p["units"], "imperial");
    assert_eq!(p["error"], "cannot reach Open-Meteo (offline?)");
}

// ---- When it fetches ----

#[tokio::test]
async fn without_a_location_the_part_is_null_and_nothing_is_fetched() {
    let s = setup(None, vec![Ok(answer())], None);
    assert_eq!(part(&s), Value::Null);
    s.weather
        .shown(live_peer(), vec!["DP-1".into()])
        .await
        .unwrap();
    assert!(!s.weather.due().await);
    assert!(s.weather.refresh().await.is_err());
    assert_eq!(s.fake.calls(), 0);
}

#[tokio::test]
async fn nothing_is_fetched_while_no_desktop_shows() {
    let s = setup(Some(LONDON), vec![Ok(answer())], None);
    assert!(!s.weather.due().await);
    let peer = live_peer();
    s.weather
        .shown(peer.clone(), vec!["DP-1".into()])
        .await
        .unwrap();
    assert!(s.weather.due().await);
    s.weather.shown(peer, vec![]).await.unwrap();
    assert!(!s.weather.due().await);
    assert_eq!(s.fake.calls(), 0);
}

#[tokio::test]
async fn fetches_every_thirty_minutes_while_shown() {
    let s = setup(Some(LONDON), vec![Ok(answer()), Ok(answer())], None);
    s.weather
        .shown(live_peer(), vec!["DP-1".into()])
        .await
        .unwrap();
    assert!(s.weather.due().await);
    s.weather.fetch().await;
    assert_eq!(s.fake.calls(), 1);
    assert!(s.fake.urls.lock().unwrap()[0].contains("latitude=51.5&longitude=-0.1&"));
    s.now.fetch_add(29 * MIN, Ordering::SeqCst);
    assert!(!s.weather.due().await);
    s.now.fetch_add(MIN, Ordering::SeqCst);
    assert!(s.weather.due().await);
}

#[tokio::test]
async fn a_failure_keeps_the_reading_and_is_tried_again_later() {
    let s = setup(
        Some(LONDON),
        vec![
            Ok(answer()),
            Err("cannot reach Open-Meteo (offline?)".into()),
        ],
        None,
    );
    s.weather
        .shown(live_peer(), vec!["DP-1".into()])
        .await
        .unwrap();
    s.weather.fetch().await;
    s.now.fetch_add(30 * MIN, Ordering::SeqCst);
    s.weather.fetch().await;
    let p = s.weather.get().await;
    assert_eq!(p["now"]["temp"], json!(4.1));
    assert_eq!(p["error"], "cannot reach Open-Meteo (offline?)");
    // Not again at once, but after RETRY.
    assert!(!s.weather.due().await);
    s.now.fetch_add(RETRY, Ordering::SeqCst);
    assert!(s.weather.due().await);
}

#[tokio::test]
async fn a_closed_connection_shows_no_desktop() {
    let s = setup(Some(LONDON), vec![], None);
    let peer = live_peer();
    s.weather
        .shown(peer.clone(), vec!["DP-1".into(), "eDP-1".into()])
        .await
        .unwrap();
    assert!(s.weather.due().await);
    peer.close();
    for _ in 0..50 {
        if !s.weather.due().await {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(!s.weather.due().await);
}

#[tokio::test]
async fn too_many_monitors_are_refused() {
    let s = setup(Some(LONDON), vec![], None);
    let many = (0..17).map(|i| format!("DP-{i}")).collect();
    assert!(s.weather.shown(live_peer(), many).await.is_err());
}

#[tokio::test]
async fn the_reading_survives_a_restart_for_the_same_place() {
    let store = Store::open_in_memory().unwrap();
    let s = setup(Some(LONDON), vec![Ok(answer())], Some(store.clone()));
    s.weather.refresh().await.unwrap();
    assert_eq!(s.fake.calls(), 1);

    let again = setup(Some(LONDON), vec![], Some(store.clone()));
    assert_eq!(part(&again)["now"]["temp"], json!(4.1));
    again
        .weather
        .shown(live_peer(), vec!["DP-1".into()])
        .await
        .unwrap();
    assert!(!again.weather.due().await, "under 30 minutes old");

    // Another place: not shown.
    let elsewhere = setup(
        Some(LocationConfig {
            latitude: 48.85,
            longitude: 2.35,
        }),
        vec![],
        Some(store),
    );
    assert_eq!(part(&elsewhere)["at"], Value::Null);
}

#[tokio::test]
async fn unsetting_the_location_deletes_the_stored_reading() {
    let store = Store::open_in_memory().unwrap();
    let s = setup(Some(LONDON), vec![Ok(answer())], Some(store.clone()));
    s.weather.refresh().await.unwrap();
    let count = |store: &Store| -> i64 {
        store
            .conn()
            .query_row("SELECT COUNT(*) FROM weather_reading", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count(&store), 1);
    let off = setup(None, vec![], Some(store.clone()));
    assert_eq!(part(&off), Value::Null);
    assert_eq!(count(&store), 0);
}

#[tokio::test]
async fn refresh_fetches_whatever_the_age() {
    let s = setup(Some(LONDON), vec![Ok(answer()), Ok(answer())], None);
    s.weather.refresh().await.unwrap();
    let p = s.weather.refresh().await.unwrap();
    assert_eq!(s.fake.calls(), 2);
    assert_eq!(p["now"]["code"], json!(2));
    assert_eq!(part(&s), p);
}

// ---- From GeoClue (#431) ----

#[tokio::test]
async fn from_geoclue_nothing_is_fetched_before_a_place() {
    let s = setup_with(None, true, vec![Ok(answer())], None);
    assert_eq!(part(&s), Value::Null);
    s.weather
        .shown(live_peer(), vec!["DP-1".into()])
        .await
        .unwrap();
    assert!(!s.weather.due().await);
    assert!(s.weather.refresh().await.is_err());
    s.weather.locate(51.5072, -0.1276).await;
    assert!(s.weather.due().await);
    s.weather.fetch().await;
    assert!(s.fake.urls.lock().unwrap()[0].contains("latitude=51.5&longitude=-0.1&"));
}

#[tokio::test]
async fn a_fixed_location_ignores_geoclue() {
    let s = setup(Some(LONDON), vec![Ok(answer())], None);
    s.weather.locate(48.85, 2.35).await;
    s.weather.refresh().await.unwrap();
    assert!(s.fake.urls.lock().unwrap()[0].contains("latitude=51.5&longitude=-0.1&"));
}

#[tokio::test]
async fn from_geoclue_the_last_place_stands_until_it_answers() {
    let store = Store::open_in_memory().unwrap();
    let s = setup_with(None, true, vec![Ok(answer())], Some(store.clone()));
    s.weather.locate(51.5072, -0.1276).await;
    s.weather.refresh().await.unwrap();

    // A restart shows the reading, for the place it was for.
    let again = setup_with(None, true, vec![], Some(store.clone()));
    assert_eq!(part(&again)["now"]["temp"], json!(4.1));
    // The same place keeps it; another drops it, and fetches.
    again.weather.locate(51.48, -0.14).await;
    assert_eq!(part(&again)["now"]["temp"], json!(4.1));
    again.weather.locate(48.85, 2.35).await;
    assert_eq!(again.weather.get().await["now"], Value::Null);
    again
        .weather
        .shown(live_peer(), vec!["DP-1".into()])
        .await
        .unwrap();
    assert!(again.weather.due().await);
}

/// Answers once let go, so a test can act while a fetch is asked.
struct Gate {
    open: tokio::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
}

impl Fetcher for Gate {
    fn get<'a>(
        &'a self,
        _url: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send + 'a>>
    {
        Box::pin(async move {
            if let Some(rx) = self.open.lock().await.take() {
                let _ = rx.await;
            }
            Ok(answer())
        })
    }
}

#[tokio::test]
async fn a_fetch_for_a_place_geoclue_moved_from_is_dropped() {
    let (let_go, rx) = tokio::sync::oneshot::channel();
    let weather = Weather::new(
        Arc::new(StateHub::new()),
        None,
        true,
        Units::Metric,
        Parts {
            fetcher: Box::new(Gate {
                open: tokio::sync::Mutex::new(Some(rx)),
            }),
            store: None,
            clock: Arc::new(|| DAY0 * 1000 + 9 * H + 42 * MIN),
        },
    );
    weather.locate(48.85, 2.35).await;
    let w = weather.clone();
    let asked = tokio::spawn(async move { w.fetch().await });
    tokio::task::yield_now().await;
    // GeoClue answers London while Paris is being asked.
    weather.locate(51.5072, -0.1276).await;
    let_go.send(()).unwrap();
    asked.await.unwrap();
    assert_eq!(weather.get().await["now"], Value::Null, "no Paris reading");
    weather
        .shown(live_peer(), vec!["DP-1".into()])
        .await
        .unwrap();
    assert!(weather.due().await, "London is fetched next");
}
