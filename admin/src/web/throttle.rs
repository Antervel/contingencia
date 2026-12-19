// Login throttling (ticket E4-10, step 6): failed logins are counted per
// client address and globally. Past a few free attempts, the response to
// the next attempt from that address is delayed, increasingly, up to a
// maximum; past a limit, that address is refused for a short time. A
// global flood (many addresses) adds a small delay for everyone. Only a
// counter and times are kept, and a success clears the address's entry.
// The page never says how close an attempt was or how many remain.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The limits (settings with defaults, recorded in FINDINGS-E4.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThrottleConfig {
    /// Failures from one address before any delay.
    pub free_failures: u32,
    /// The first delay; it doubles with each further failure.
    pub base_delay: Duration,
    /// The longest delay of one attempt.
    pub max_delay: Duration,
    /// Failures from one address after which it is refused.
    pub refuse_after: u32,
    /// How long such an address is refused.
    pub refusal: Duration,
    /// The window in which failures are counted.
    pub window: Duration,
    /// Failures from all addresses in the window before the global delay.
    pub global_limit: usize,
    /// The delay every attempt gets while the global limit is passed.
    pub global_delay: Duration,
}

impl Default for ThrottleConfig {
    fn default() -> Self {
        Self {
            free_failures: 3,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(30),
            refuse_after: 20,
            refusal: Duration::from_secs(300),
            window: Duration::from_secs(900),
            global_limit: 50,
            global_delay: Duration::from_secs(2),
        }
    }
}

/// What to do with an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Check the password after waiting this long.
    Wait(Duration),
    /// Refuse without checking (the address is refused for now).
    Refuse,
}

#[derive(Debug, Clone)]
struct Entry {
    failures: u32,
    first: Instant,
    refused_until: Option<Instant>,
}

/// The throttle.
pub struct Throttle {
    config: ThrottleConfig,
    per_address: Mutex<HashMap<IpAddr, Entry>>,
    global: Mutex<VecDeque<Instant>>,
}

impl Throttle {
    pub fn new(config: ThrottleConfig) -> Self {
        Self {
            config,
            per_address: Mutex::new(HashMap::new()),
            global: Mutex::new(VecDeque::new()),
        }
    }

    pub fn config(&self) -> &ThrottleConfig {
        &self.config
    }

    /// The decision for an attempt from `address`, now.
    pub fn decide(&self, address: IpAddr) -> Decision {
        let now = Instant::now();
        let mut per = self.per_address.lock().unwrap_or_else(|e| e.into_inner());
        let mut delay = Duration::ZERO;
        if let Some(entry) = per.get_mut(&address) {
            if now.duration_since(entry.first) > self.config.window {
                per.remove(&address);
            } else {
                if let Some(until) = entry.refused_until {
                    if now < until {
                        return Decision::Refuse;
                    }
                    entry.refused_until = None;
                }
                if entry.failures > self.config.free_failures {
                    let over = entry.failures - self.config.free_failures - 1;
                    let factor = 1u32.checked_shl(over.min(16)).unwrap_or(u32::MAX);
                    delay = self
                        .config
                        .base_delay
                        .saturating_mul(factor)
                        .min(self.config.max_delay);
                }
            }
        }
        drop(per);
        if self.global_failures(now) > self.config.global_limit {
            delay = delay.max(self.config.global_delay);
        }
        Decision::Wait(delay)
    }

    /// Record a failed attempt.
    pub fn failure(&self, address: IpAddr) {
        let now = Instant::now();
        let mut per = self.per_address.lock().unwrap_or_else(|e| e.into_inner());
        let entry = per.entry(address).or_insert(Entry {
            failures: 0,
            first: now,
            refused_until: None,
        });
        entry.failures += 1;
        if entry.failures >= self.config.refuse_after {
            entry.refused_until = Some(now + self.config.refusal);
            entry.failures = self.config.free_failures;
        }
        drop(per);
        self.global
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(now);
    }

    /// Record a success: the address's count is cleared.
    pub fn success(&self, address: IpAddr) {
        self.per_address
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&address);
    }

    /// The failures from all addresses within the window.
    fn global_failures(&self, now: Instant) -> usize {
        let mut global = self.global.lock().unwrap_or_else(|e| e.into_inner());
        while global
            .front()
            .is_some_and(|t| now.duration_since(*t) > self.config.window)
        {
            global.pop_front();
        }
        global.len()
    }

    /// The longest an owner waits before the password is checked: the
    /// longest delay, or the refusal on the address the failures came
    /// from; from another address, the global delay.
    pub fn longest_wait(&self) -> (Duration, Duration) {
        (
            self.config.max_delay.max(self.config.refusal),
            self.config.global_delay,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quick() -> ThrottleConfig {
        ThrottleConfig {
            free_failures: 3,
            base_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(80),
            refuse_after: 20,
            refusal: Duration::from_millis(200),
            window: Duration::from_secs(60),
            global_limit: 30,
            global_delay: Duration::from_millis(5),
        }
    }

    fn ip(last: u8) -> IpAddr {
        IpAddr::from([10, 0, 0, last])
    }

    #[test]
    fn ten_failures_in_a_row_are_slowed_up_to_the_maximum() {
        let t = Throttle::new(quick());
        let mut delays = Vec::new();
        for _ in 0..10 {
            match t.decide(ip(1)) {
                Decision::Wait(d) => delays.push(d),
                Decision::Refuse => panic!("refused too early"),
            }
            t.failure(ip(1));
        }
        assert_eq!(delays[..4], [Duration::ZERO; 4], "the free attempts");
        assert_eq!(delays[4], Duration::from_millis(10));
        assert_eq!(delays[5], Duration::from_millis(20));
        assert_eq!(delays[9], Duration::from_millis(80), "capped");
    }

    #[test]
    fn the_owner_gets_in_after_the_delay_and_the_count_clears() {
        let t = Throttle::new(quick());
        for _ in 0..10 {
            t.failure(ip(1));
        }
        // The next attempt waits, then (the right password) succeeds.
        assert!(matches!(t.decide(ip(1)), Decision::Wait(d) if d <= quick().max_delay));
        t.success(ip(1));
        assert_eq!(t.decide(ip(1)), Decision::Wait(Duration::ZERO));
    }

    #[test]
    fn past_the_limit_an_address_is_refused_for_a_short_time() {
        let t = Throttle::new(quick());
        for _ in 0..20 {
            t.failure(ip(2));
        }
        assert_eq!(t.decide(ip(2)), Decision::Refuse);
        // Another address is not refused.
        assert!(matches!(t.decide(ip(3)), Decision::Wait(_)));
        std::thread::sleep(Duration::from_millis(250));
        assert!(
            matches!(t.decide(ip(2)), Decision::Wait(_)),
            "the refusal ends"
        );
    }

    #[test]
    fn a_flood_from_many_addresses_slows_everyone_a_little() {
        let t = Throttle::new(quick());
        for n in 0..40 {
            t.failure(ip(n));
        }
        assert_eq!(t.decide(ip(200)), Decision::Wait(Duration::from_millis(5)));
    }
}
