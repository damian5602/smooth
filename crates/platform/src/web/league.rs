//! Riot Live Client Data API, available during a match.
use super::{request, Request};
use serde_json::Value;

pub(super) const PLAYER: &str = "https://127.0.0.1:2999/liveclientdata/activeplayername";
pub(super) const PLAYERS: &str = "https://127.0.0.1:2999/liveclientdata/playerlist";

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Match {
    pub respawn: u32,
    pub score: Option<[u32; 2]>,
}
impl Match {
    pub fn width(self) -> f32 {
        let score = if self.score.is_some() { 64. } else { 0. };
        score + if self.respawn > 0 { 42. } else { 0. }
    }
}
fn score(team: &str, list: &Value) -> Option<[u32; 2]> {
    if !matches!(team, "ORDER" | "CHAOS") {
        return None;
    }
    let mut kills = [0u32; 2];
    for player in list.as_array()? {
        let side = player["team"].as_str()?;
        if !matches!(side, "ORDER" | "CHAOS") {
            return None;
        }
        let n = player["scores"]["kills"].as_u64()?;
        let i = usize::from(side != team);
        kills[i] = kills[i].checked_add(u32::try_from(n).ok()?)?;
    }
    Some(kills)
}
fn status(name: &str, list: &Value) -> Option<Match> {
    if name.is_empty() {
        return None;
    }
    let mut players = list.as_array()?.iter().filter(|p| p["riotId"].as_str() == Some(name) || (!name.contains('#') && p["summonerName"].as_str() == Some(name)));
    let me = players.next()?;
    if players.next().is_some() {
        return None;
    }
    let seconds = if me["isDead"].as_bool()? { me["respawnTimer"].as_f64()? } else { 0. };
    let score = me["team"].as_str().and_then(|side| score(side, list));
    (0.0..=999.).contains(&seconds).then_some(Match { respawn: seconds.ceil() as u32, score })
}
pub fn current() -> Option<Match> {
    let fetch = |url: &str| serde_json::from_slice::<Value>(&request(url, 256 * 1024, |_| {}, Request::League).ok()?).ok();
    status(fetch(PLAYER)?.as_str()?, &fetch(PLAYERS)?)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_side_first() {
        let players = serde_json::json!([{"team":"ORDER","scores":{"kills":7}},{"team":"CHAOS","scores":{"kills":3}},{"team":"ORDER","scores":{"kills":1}}]);
        assert_eq!(score("CHAOS", &players), Some([3, 8]));
        assert_eq!(score("ORDER", &players), Some([8, 3]));
        assert_eq!(score("ORDER", &serde_json::json!([{"team":"ORDER","scores":{"kills":0}}])), Some([0, 0]));
    }
    #[test]
    fn own_timer_only() {
        let players = serde_json::json!([{"riotId":"Me#EU","summonerName":"Me","isDead":true,"respawnTimer":4.3},{"riotId":"Me#NA","summonerName":"Me","isDead":false}]);
        assert_eq!(status("Me#EU", &players).unwrap().respawn, 5);
        assert_eq!(status("Me#NA", &players).unwrap().respawn, 0);
        assert_eq!(status("Me", &players), None);
        assert_eq!(status("", &players), None);
    }
    #[test]
    #[ignore = "requires a running match"]
    fn live_timer() {
        let value = current();
        println!("Match: {value:?}");
        assert!(value.is_some());
    }
}
