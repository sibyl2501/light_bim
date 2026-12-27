//! 画面を描き直す頻度。ふだんは画面に合わせて描き、レンダリングや省電力を優先する間だけ1秒30コマに抑える。

use std::time::{Duration, Instant};

/// 描き直す頻度の決め方
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Pace {
    /// レンダリングの計算中と、省電力や発熱のときだけ抑える
    #[default]
    Auto,
    /// 抑えない
    Full,
    /// いつも抑える
    Half,
}

impl Pace {
    /// (値, 設定ファイルでの名前, 画面での名前)
    pub const ALL: [(Pace, &str, &str); 3] = [(Pace::Auto, "auto", "自動"), (Pace::Full, "full", "常に滑らか"), (Pace::Half, "half", "常に省電力")];
}

/// 抑えるときのコマの間隔。60Hzの画面の2回分にそろえる。
const GAP: Duration = Duration::from_nanos(33_333_333);
/// 操作の途中で滑らかさが変わらないように、これだけ止まった後にだけ切り替える
const PAUSE: Duration = Duration::from_millis(300);
/// 熱が下がってから、抑えるのをやめるまでの時間
const COOL: Duration = Duration::from_secs(30);

/// 次のコマを描いてよい時刻を決める
pub struct Clock {
    next: Instant,
    /// 最後に操作か動きがあった時刻
    moved: Instant,
    pub slow: bool,
}

impl Clock {
    pub fn new(now: Instant) -> Self {
        Clock { next: now, moved: now, slow: false }
    }

    /// 操作があった。slow は、今の設定と状態なら抑えるべきか。
    pub fn touch(&mut self, now: Instant, slow: bool) {
        if now.saturating_duration_since(self.moved) >= PAUSE {
            self.slow = slow;
        }
        self.moved = now;
    }

    /// 時刻 t に描きたいとき、実際に描く時刻
    pub fn at(&self, t: Instant) -> Instant {
        if self.slow { t.max(self.next) } else { t }
    }

    /// t に描き始めた。続けて描くときは、間隔が画面とずれないように、前の予定からの間隔で次を決める。
    pub fn drew(&mut self, t: Instant) {
        let on_time = t >= self.next && t - self.next < GAP / 2;
        self.next = if on_time { self.next } else { t } + GAP;
    }

    /// 動きが続いている
    pub fn moving(&mut self, now: Instant) {
        self.moved = now;
    }
}

/// Macの低電力モードと発熱の状態
#[derive(Default)]
pub struct Power {
    checked: Option<Instant>,
    /// 最後に熱いと分かった時刻
    hot: Option<Instant>,
    low: bool,
}

impl Power {
    /// 描き直しを抑えるべきか。Macの状態を調べるのは2秒に1回まで。
    pub fn tight(&mut self, now: Instant) -> bool {
        if self.checked.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(2)) {
            self.checked = Some(now);
            let (low, hot) = read();
            self.note(now, low, hot);
        }
        self.judge(now)
    }

    fn note(&mut self, now: Instant, low: bool, hot: bool) {
        self.low = low;
        if hot {
            self.hot = Some(now);
        }
    }

    fn judge(&self, now: Instant) -> bool {
        self.low || self.hot.is_some_and(|t| now.saturating_duration_since(t) < COOL)
    }
}

/// (低電力モードか, 発熱が serious 以上か)。fair は、ふつうに使っていてもなるので含めない。
#[cfg(target_os = "macos")]
fn read() -> (bool, bool) {
    use objc2_foundation::{NSProcessInfo, NSProcessInfoThermalState};
    let info = NSProcessInfo::processInfo();
    (info.isLowPowerModeEnabled(), info.thermalState().0 >= NSProcessInfoThermalState::Serious.0)
}

#[cfg(not(target_os = "macos"))]
fn read() -> (bool, bool) {
    (false, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn frames_keep_an_even_interval() {
        let t = Instant::now();
        let mut c = Clock::new(t);
        c.touch(t + 400 * MS, true);
        // 止まった状態からの最初の1コマは、待たずに描く
        let first = t + 400 * MS;
        assert_eq!(c.at(first), first);
        c.drew(first);
        // 描き始めが毎回2ms遅れても、ずれは積み重ならない
        for k in 1..100u32 {
            let due = c.at(first);
            assert_eq!(due, first + GAP * k);
            c.drew(due + 2 * MS);
        }
        // 遅れたときは、遅れを取り戻そうと続けて描かない
        let late = c.at(first) + 25 * MS;
        c.drew(late);
        assert_eq!(c.at(late), late + GAP);
    }

    #[test]
    fn rate_changes_only_after_a_pause() {
        let t = Instant::now();
        let mut c = Clock::new(t);
        for k in 1..50 {
            c.touch(t + 20 * k * MS, true);
            assert!(!c.slow, "操作の途中で切り替わった");
        }
        let t = t + 980 * MS;
        c.touch(t + PAUSE, true);
        assert!(c.slow);
        c.moving(t + 550 * MS);
        c.touch(t + 700 * MS, false);
        assert!(c.slow, "動きの途中で切り替わった");
        c.touch(t + 1000 * MS, false);
        assert!(!c.slow);
        assert_eq!(c.at(t), t);
    }

    #[test]
    fn heat_is_released_slowly_and_low_power_at_once() {
        let t = Instant::now();
        let s = Duration::from_secs(1);
        let mut p = Power::default();
        assert!(!p.judge(t));
        p.note(t, false, true);
        p.note(t + 10 * s, false, false);
        assert!(p.judge(t + 29 * s) && !p.judge(t + 30 * s));
        p.note(t + 40 * s, true, false);
        assert!(p.judge(t + 40 * s));
        p.note(t + 43 * s, false, false);
        assert!(!p.judge(t + 43 * s));
    }
}
