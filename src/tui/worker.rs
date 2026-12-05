//! Обмен с мышью в отдельном потоке, чтобы окно не подвисало, пока мышь отвечает по радио.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::battery;
use crate::eeprom::{Image, Settings};
use crate::hid::{self, Battery, Device, Info};

/// Как часто проверять связь и активную ступень (её меняет кнопка DPI на самой мыши).
const POLL: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(500);

pub enum Req {
    Reload,
    /// Записать настройки; строка — что показать после записи.
    Apply(Box<Settings>, String),
}

#[derive(Clone, PartialEq)]
pub enum Link {
    Searching,
    NoDongle(String),
    Asleep,
    Online,
}

pub struct Loaded {
    pub settings: Settings,
    pub info: Info,
    pub dongle: String,
    pub path: PathBuf,
}

pub enum Msg {
    Link(Link),
    Loaded(Box<Loaded>),
    /// Мышь поменяла что-то сама (кнопкой DPI).
    Changed(Box<Settings>),
    Battery(Option<Battery>),
    Saved(String),
    Failed(String),
}

struct State {
    dev: Device,
    img: Image,
}

pub fn run(device: Option<PathBuf>, rx: Receiver<Req>, tx: Sender<Msg>) {
    if std::env::var_os("VXE_DEMO").is_some() {
        return demo(rx, tx);
    }
    let mut conn: Option<Device> = None;
    let mut state: Option<State> = None;
    let mut link = Link::Searching;
    let mut last_poll = Instant::now() - POLL;
    let mut last_battery: Option<Option<Battery>> = None;
    let mut send_battery = |b: Option<Battery>| {
        if last_battery.as_ref() != Some(&b) {
            last_battery = Some(b.clone());
            let _ = tx.send(Msg::Battery(b));
        }
    };
    let set_link = |l: Link, link: &mut Link| {
        if *link != l {
            *link = l.clone();
            let _ = tx.send(Msg::Link(l));
        }
    };

    loop {
        let req = match rx.recv_timeout(TICK) {
            Ok(r) => Some(r),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };

        // батарея: из ядра — каждые полсекунды, это просто чтение файла
        let kernel = battery::from_kernel();
        if kernel.is_some() {
            send_battery(kernel.clone());
        }

        if matches!(req, Some(Req::Reload)) {
            state = None;
        }
        let poll_due = last_poll.elapsed() >= POLL;
        if req.is_none() && !poll_due && state.is_some() {
            continue;
        }
        last_poll = Instant::now();
        let applying = matches!(req, Some(Req::Apply(..)));

        // устройство
        if conn.is_none() && state.is_none() {
            match Device::open(device.as_deref()) {
                Ok(d) => conn = Some(d),
                Err(e) => {
                    set_link(Link::NoDongle(e.to_string()), &mut link);
                    continue;
                }
            }
        }

        let result = (|| -> hid::Result<()> {
            if state.is_none() {
                let mut dev = conn.take().expect("устройство открыто выше");
                if !dev.online()? {
                    conn = Some(dev);
                    return Err(hid::Error::Asleep);
                }
                let info = dev.info()?;
                let img = Image::read(&mut dev)?;
                let _ = tx.send(Msg::Loaded(Box::new(Loaded {
                    settings: Settings::decode(&img),
                    info,
                    dongle: dev.name.clone(),
                    path: dev.path.clone(),
                })));
                state = Some(State { dev, img });
            }
            let st = state.as_mut().unwrap();
            if !st.dev.online()? {
                return Err(hid::Error::Asleep);
            }
            match req {
                Some(Req::Apply(new, label)) => {
                    new.validate().map_err(hid::Error::Invalid)?;
                    let base = Settings::decode(&st.img);
                    let mut out = st.img.clone();
                    new.apply(&base, &mut out);
                    out.write_diff(&st.img, &mut st.dev)?;
                    st.img = out;
                    let _ = tx.send(Msg::Saved(label));
                }
                _ => {
                    // ступень могли переключить кнопкой на мыши
                    let head = st.dev.read_eeprom(0, 10)?;
                    if head[..] != st.img.0[..10] {
                        st.img.0[..10].copy_from_slice(&head);
                        let _ = tx.send(Msg::Changed(Box::new(Settings::decode(&st.img))));
                    }
                }
            }
            if kernel.is_none() {
                send_battery(Some(st.dev.battery()?));
            }
            Ok(())
        })();

        match result {
            Ok(()) => set_link(Link::Online, &mut link),
            // мышь уснула посреди обмена — это не ошибка, а сон
            Err(hid::Error::Asleep | hid::Error::Timeout(_)) => {
                set_link(Link::Asleep, &mut link);
                if applying {
                    let _ = tx.send(Msg::Failed(
                        crate::i18n::t("The mouse is asleep — not saved. Move it and retry", "Мышь спит — не записал. Подвигай её и повтори")
                            .into(),
                    ));
                    if let Some(st) = &state {
                        let _ = tx.send(Msg::Changed(Box::new(Settings::decode(&st.img))));
                    }
                }
            }
            Err(e @ (hid::Error::Io(_) | hid::Error::NotFound)) => {
                // донгл выдернули — переоткроем на следующем круге
                conn = None;
                state = None;
                set_link(Link::NoDongle(e.to_string()), &mut link);
            }
            Err(e) => {
                let _ = tx.send(Msg::Failed(e.to_string()));
                // после ошибки записи перечитаем, чтобы окно показывало правду
                if let Some(st) = state.take() {
                    conn = Some(st.dev);
                }
            }
        }
    }
}

/// `VXE_DEMO=1`: окно на настройках из снятого дампа, без железа — для скриншотов и README.
fn demo(rx: Receiver<Req>, tx: Sender<Msg>) {
    let mut img = Image([0xff; crate::eeprom::IMAGE_LEN]);
    let dump = include_bytes!("../testdata/r1-pro-max.bin");
    img.0[..250].copy_from_slice(&dump[..250]);
    let mut s = Settings::decode(&img);
    // ступени поинтереснее, чем две заводские
    s.stages = 4;
    s.active = 1;
    for (i, v) in [400, 800, 1600, 3200].into_iter().enumerate() {
        s.dpi[i] = crate::eeprom::Dpi { x: v, y: v };
    }
    let info = Info { mouse_fw: "1.20".into(), dongle_fw: None, cid: 2, mid: 34 };
    let _ = tx.send(Msg::Link(Link::Online));
    let _ = tx.send(Msg::Battery(Some(Battery { level: 76, charging: false, millivolts: 3920 })));
    let _ = tx.send(Msg::Loaded(Box::new(Loaded {
        settings: s,
        info,
        dongle: "Compx VXE NordicMouse 1K Dongle".into(),
        path: "/dev/hidraw5".into(),
    })));
    while let Ok(req) = rx.recv() {
        if let Req::Apply(_, label) = req {
            let _ = tx.send(Msg::Saved(label));
        }
    }
}
