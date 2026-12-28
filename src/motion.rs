//! Movement that does not belong to a theme: curves, the camera spring and the rhythm of a held button.

/// Same curves as CSS `cubic-bezier(a, b, c, d)`.
pub fn bezier([a, b, c, d]: [f32; 4], x: f32) -> f32 {
    if x <= 0. { return 0. }
    if x >= 1. { return 1. }
    let at = |p: f32, q: f32, t: f32| 3. * (1. - t).powi(2) * t * p + 3. * (1. - t) * t * t * q + t.powi(3);
    let (mut lo, mut hi) = (0f32, 1f32);
    for _ in 0..20 {
        let t = (lo + hi) / 2.;
        if at(a, c, t) < x { lo = t } else { hi = t }
    }
    at(b, d, (lo + hi) / 2.)
}
pub const EASE: [f32; 4] = [0.2, 0.9, 0.25, 1.];

/// Whether the list scrolls to the selected game.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Follow { #[default] No, /** something changed while the mouse was in use: only if the game is out of sight now */ Look, /** that was so, and it is on its way */ Show, /** keys and controller: it stays in the middle part */ Middle }

/// Critically damped spring. Speed carries over when the target changes, so it never snaps.
#[derive(Default)]
pub struct Camera { pub pos: f32, pub speed: f32, pub target: f32, /** since when it goes along with the covers, how far, and how much of that is done */ along: Option<(f64, f32, f32)> }

impl Camera {
    /// The mockup's stiffness.
    pub const W: f32 = 11.;

    /// Keep an item (at `from`, `size` long) away from the edges of the view.
    pub fn aim(&mut self, from: f32, size: f32, view: f32, content: f32) {
        let m = (view * 0.35).min((view - size) / 2.).max(0.);
        let a = from - self.pos;
        let want = if a < m { from - m } else if a + size > view - m { from + size + m - view } else { self.pos };
        self.target = want.clamp(0., (content - view).max(0.));
    }
    /// Aims at the item if it has to, and says how to go on.
    pub fn follow(&mut self, f: Follow, from: f32, size: f32, view: f32, content: f32) -> Follow {
        if f == Follow::Middle { self.aim(from, size, view, content); return f }
        let max = (content - view).max(0.);
        let at = self.target.clamp(0., max);
        if f == Follow::No || f == Follow::Look && (0. ..view).contains(&(from + size / 2. - at)) { return Follow::No }
        self.target = if from < at { from } else { at.max(from + size - view) }.clamp(0., max);
        Follow::Show
    }
    /// The covers glide to other rows because there is more or less room. The list goes exactly along with the selected one,
    /// which so stays where it is on the screen. Going back, everything is where it was. Halfway, the rest is still to be done.
    pub fn go_along(&mut self, by: f32, now: f64) { let rest = self.along.map_or(0., |a| a.1 - a.2); self.along = Some((now, rest + by, 0.)) }
    /// True while it goes along; `time` is how long the covers take, in seconds.
    pub fn going_along(&mut self, now: f64, time: f32) -> bool {
        let Some((from, by, done)) = self.along else { return false };
        let p = if time > 0. { ((now - from) as f32 / time).min(1.) } else { 1. };
        let to = by * bezier(EASE, p);
        self.pos += to - done;
        self.target += to - done;
        self.along = (p < 1.).then_some((from, by, to));
        true
    }
    /// Returns true while still moving.
    pub fn step(&mut self, mut dt: f32, max: f32, w: f32) -> bool {
        while dt > 0. {
            let h = dt.min(0.008);
            dt -= h;
            self.speed += (w * w * (self.target - self.pos) - 2. * w * self.speed) * h;
            self.pos += self.speed * h;
        }
        if self.pos < 0. || self.pos > max {
            self.pos = self.pos.clamp(0., max);
            self.speed = 0.;
        }
        (self.target - self.pos).abs() > 0.1 || self.speed.abs() > 1.
    }
}

/// A held direction: first step at once, the next after 380 ms, then one every 90 ms, unless set otherwise.
pub struct Held<D> { dir: Option<D>, next: f64, pub after: f64, pub every: f64 }
impl<D> Default for Held<D> { fn default() -> Self { Self { dir: None, next: 0., after: 0.380, every: 0.090 } } }

impl<D: Copy + PartialEq> Held<D> {
    pub fn press(&mut self, d: D, now: f64) { self.dir = Some(d); self.next = now + self.after }
    pub fn release(&mut self, d: D) { if self.dir == Some(d) { self.dir = None } }
    pub fn clear(&mut self) { self.dir = None }
    pub fn active(&self) -> bool { self.dir.is_some() }
    /// The step that is due, if any. After a hitch it does not try to catch up.
    pub fn due(&mut self, now: f64) -> Option<D> {
        let d = self.dir?;
        if now < self.next { return None }
        self.next = (self.next + self.every).max(now);
        Some(d)
    }
}

/// Names: is the mouse on its way from a name to the page? Then the names it crosses must not take over.
/// `from` is where it was up to 120 ms ago. It has to go more sideways than up or down, inside the triangle to the list's right edge.
pub fn aiming(from: Option<(f32, f32)>, (x, y): (f32, f32), right: f32, high: f32) -> bool {
    let Some((ax, ay)) = from else { return false };
    let dx = x - ax;
    if dx < 3. || dx <= (y - ay).abs() || right <= ax { return false }
    let k = dx / (right - ax);
    y >= ay * (1. - k) - 2. && y <= ay + (high - ay) * k + 2.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_match_css() {
        assert!((bezier([0.25, 0.1, 0.25, 1.], 0.5) - 0.8024).abs() < 0.002); // CSS "ease" at half time
        assert_eq!(bezier(EASE, 0.), 0.);
        assert_eq!(bezier(EASE, 1.), 1.);
    }
    #[test]
    fn camera_never_jumps_and_keeps_its_speed() {
        // 50 items of 236 px, a step every 90 ms, 165 Hz
        let (mut c, view, content) = (Camera::default(), 1920., 128. + 50. * 236. - 26.);
        let (mut biggest, mut off, mut last_v) = (0f32, 0, 0f32);
        for f in 0..(165 * 8) {
            let item = ((f as f32 / 165. / 0.09) as usize).min(49) as f32;
            c.aim(64. + item * 236., 210., view, content);
            let before = c.pos;
            c.step(1. / 165., content - view, Camera::W);
            biggest = biggest.max((c.pos - before).abs());
            if c.pos < content - view { assert!((c.speed - last_v).abs() < 600., "speed jumped") }
            last_v = c.speed;
            let x = 64. + item * 236. - c.pos;
            // at the end of the list there is no margin left, so the last cover's edge may trail for a moment
            if x < 0. || x + 140. > view { off += 1 }
        }
        assert!(biggest < 236. / 5., "moved {biggest} px in one frame");
        assert_eq!(off, 0, "selected game left the screen");
        assert!((c.pos - (content - view)).abs() < 1.);
    }
    #[test]
    fn the_mouse_does_not_scroll_the_list() {
        // a cover near the lower edge, chosen with the mouse, and then something happens
        let mut c = Camera { pos: 500., speed: 0., target: 500., along: None };
        assert_eq!((c.follow(Follow::Look, 1200., 300., 1000., 5000.), c.target), (Follow::No, 500.));
        // with the keys it goes to the middle part, as before
        assert_eq!(c.follow(Follow::Middle, 1200., 300., 1000., 5000.), Follow::Middle);
        assert_eq!(c.target, 850.);
        // the list changed and the game is out of sight: it comes back into view, no further
        let mut c = Camera { pos: 500., speed: 0., target: 500., along: None };
        assert_eq!((c.follow(Follow::Look, 2000., 300., 1000., 5000.), c.target), (Follow::Show, 1300.));
        c.pos = 1200.;
        assert_eq!((c.follow(Follow::Show, 2000., 300., 1000., 5000.), c.target), (Follow::Show, 1300.), "it does not stop half way");
    }
    #[test]
    fn making_room_leaves_the_game_where_it_is() {
        // the side panel opens, half way it closes again; the wheel turned a little in between
        let mut c = Camera { pos: 416., target: 416., ..Default::default() };
        c.go_along(787., 0.);
        for i in 1..=15 { assert!(c.going_along(i as f64 * 0.01, 0.5)) }
        assert!(c.pos > 600. && c.pos < 416. + 787., "{}", c.pos);
        c.go_along(-787., 0.15);
        for i in 1..=60 { c.going_along(0.15 + i as f64 * 0.01, 0.5); }
        assert!((c.pos - 416.).abs() < 0.1 && (c.target - 416.).abs() < 0.1 && !c.going_along(2., 0.5), "{}", c.pos);
        c.go_along(100., 3.);
        assert!(c.going_along(3., 0.) && c.pos.round() == 516., "without a movement: at once");
    }
    #[test]
    fn heading_for_the_page_is_not_choosing() {
        let a = |to| aiming(Some((200., 500.)), to, 800., 1000.);
        assert!(a((260., 520.)) && a((260., 470.)), "sideways");
        assert!(!a((260., 570.)), "more down than sideways");
        assert!(!a((202., 500.)) && !a((100., 500.)), "hardly moved, or away from the page");
        assert!(!aiming(None, (260., 520.), 800., 1000.));
assert!(!aiming(Some((200., 100.)), (260., 45.), 800., 1000.), "sideways, but outside the triangle");
    }
    #[test]
    fn holding_repeats_in_one_rhythm() {
        let mut h = Held::default();
        h.press(1, 0.);
        let hits: Vec<f64> = (0..1000).map(|i| i as f64 / 1000.).filter(|&t| h.due(t).is_some()).collect();
        assert!((hits[0] - 0.38).abs() < 0.002 && (hits[1] - 0.47).abs() < 0.002);
        assert_eq!(hits.len(), 7);
        h.release(1);
        assert!(h.due(9.).is_none());
    }
}
