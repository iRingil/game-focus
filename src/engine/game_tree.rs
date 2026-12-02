//! Which game runs, counting the processes a game's exe started: a launcher that starts the game and closes (or
//! stays) still makes the game it started count as that game.
//!
//! A process keeps its parent's id after the parent ended, but Windows gives ids out again: a process counts as
//! started by a tracked one only when it started later than that one did.

use std::collections::HashMap;

use crate::engine::apps::AppId;

/// A process counted as a game's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tracked {
    /// The game it belongs to.
    game: AppId,
    /// When it started (Windows file time), telling it from a later process with its id.
    started: u64,
}

/// The processes of the running games: the games' own exes and everything they started, down the tree.
#[derive(Debug, Default)]
pub(crate) struct GameTree {
    /// The tracked processes by id; an ended one stays until the check that finds it gone, so the processes it
    /// started just before ending are still counted.
    tracked: HashMap<u32, Tracked>,
}

impl GameTree {
    /// Tracks process `pid`, started at `started`, as the game `game`'s: GameFocus has just started it.
    pub(crate) fn add(&mut self, pid: u32, started: u64, game: AppId) {
        self.tracked.insert(pid, Tracked { game, started });
    }

    /// Updates the tree from the running `processes` (`pid`, `parent_pid`) and the processes running the games' own
    /// exes (`roots`: `pid`, game); `start_time` gives when a running process started. Returns the game running,
    /// if any (of several, the one started first), with its processes.
    pub(crate) fn update(
        &mut self,
        processes: &[(u32, u32)],
        roots: &[(u32, AppId)],
        mut start_time: impl FnMut(u32) -> Option<u64>,
    ) -> Option<(AppId, Vec<u32>)> {
        let mut times: HashMap<u32, Option<u64>> = HashMap::new();
        let mut time = |pid: u32| -> Option<u64> { *times.entry(pid).or_insert_with(|| start_time(pid)) };
        let running: HashMap<u32, u32> = processes.iter().copied().collect();
        // 1. An id now held by a process started later than the tracked one: the tracked one ended long ago.
        self.tracked.retain(|&pid: &u32, tracked: &mut Tracked| {
            !running.contains_key(&pid) || time(pid).is_none_or(|started: u64| started == tracked.started)
        });
        // 2. The games' own processes.
        for &(pid, game) in roots {
            self.tracked.entry(pid).or_insert_with(|| Tracked { game, started: time(pid).unwrap_or_default() });
        }
        // 3. Down the tree: a process started by a tracked one, after it.
        loop {
            let mut found: Vec<(u32, Tracked)> = Vec::new();
            for (&pid, &parent) in &running {
                if self.tracked.contains_key(&pid) {
                    continue;
                }
                let Some(&by) = self.tracked.get(&parent) else { continue };
                let Some(started) = time(pid) else { continue };
                if started >= by.started {
                    found.push((pid, Tracked { game: by.game, started }));
                }
            }
            if found.is_empty() {
                break;
            }
            self.tracked.extend(found);
        }
        // 4. The ended ones go: what they started is tracked by now.
        self.tracked.retain(|pid: &u32, _| running.contains_key(pid));
        let first: Tracked = *self.tracked.values().min_by_key(|tracked: &&Tracked| tracked.started)?;
        let mut pids: Vec<u32> = self
            .tracked
            .iter()
            .filter(|(_, tracked): &(&u32, &Tracked)| tracked.game == first.game)
            .map(|(&pid, _): (&u32, &Tracked)| pid)
            .collect();
        pids.sort_unstable();
        Some((first.game, pids))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game.
    const GAME: AppId = AppId(1);

    /// Start times of the processes in a test: the pid's own value times ten, unless given.
    fn times(overrides: &[(u32, u64)]) -> impl FnMut(u32) -> Option<u64> {
        let overrides: HashMap<u32, u64> = overrides.iter().copied().collect();
        move |pid: u32| Some(overrides.get(&pid).copied().unwrap_or(u64::from(pid) * 10))
    }

    /// A game started by itself is found by its own exe.
    #[test]
    fn a_game_alone() {
        let mut tree: GameTree = GameTree::default();
        assert_eq!(tree.update(&[(5, 1)], &[(5, GAME)], times(&[])), Some((GAME, vec![5])));
        assert_eq!(tree.update(&[(6, 1)], &[], times(&[])), None);
    }

    /// The launcher stays open: the launcher and the game it started count.
    #[test]
    fn a_launcher_that_stays() {
        let mut tree: GameTree = GameTree::default();
        assert_eq!(tree.update(&[(5, 1)], &[(5, GAME)], times(&[])), Some((GAME, vec![5])));
        assert_eq!(tree.update(&[(5, 1), (7, 5), (8, 7)], &[(5, GAME)], times(&[])), Some((GAME, vec![5, 7, 8])));
    }

    /// The launcher started the game and closed between two checks: the game still counts, and keeps counting.
    #[test]
    fn a_launcher_that_closes() {
        let mut tree: GameTree = GameTree::default();
        assert_eq!(tree.update(&[(5, 1)], &[(5, GAME)], times(&[])), Some((GAME, vec![5])));
        assert_eq!(tree.update(&[(7, 5)], &[], times(&[])), Some((GAME, vec![7])));
        assert_eq!(tree.update(&[(7, 5)], &[], times(&[])), Some((GAME, vec![7])));
        assert_eq!(tree.update(&[], &[], times(&[])), None);
    }

    /// A launcher GameFocus started closes before any check: what it started counts.
    #[test]
    fn a_launcher_started_by_play() {
        let mut tree: GameTree = GameTree::default();
        tree.add(5, 50, GAME);
        assert_eq!(tree.update(&[(7, 5)], &[], times(&[])), Some((GAME, vec![7])));
    }

    /// A process with the id of an ended tracked one, or started before its parent id's tracked process, is not the
    /// game's.
    #[test]
    fn reused_ids_do_not_count() {
        let mut tree: GameTree = GameTree::default();
        assert_eq!(tree.update(&[(5, 1)], &[(5, GAME)], times(&[])), Some((GAME, vec![5])));
        // Id 5 now belongs to a later process; its child is not the game's either.
        assert_eq!(tree.update(&[(5, 1), (9, 5)], &[], times(&[(5, 95), (9, 99)])), None);
        // A process older than the tracked one whose id is its parent's.
        let mut tree: GameTree = GameTree::default();
        assert_eq!(tree.update(&[(5, 1), (3, 5)], &[(5, GAME)], times(&[])), Some((GAME, vec![5])));
    }

    /// A real launcher: `cmd` starts Character Map and closes; the map still counts as the game.
    #[test]
    #[ignore = "starts and ends Character Map on this PC"]
    fn live_launcher_that_closes() {
        use crate::system::process;

        /// The running processes as (`pid`, `parent_pid`).
        fn parents() -> Vec<(u32, u32)> {
            process::own_session_processes()
                .expect("process list")
                .into_iter()
                .map(|(pid, parent, _): (u32, u32, std::path::PathBuf)| (pid, parent))
                .collect()
        }

        use std::os::windows::process::CommandExt;

        // `raw_arg`: cmd reads its own quotes; Rust's escaping (`\"`) would confuse it.
        let launcher: std::process::Child = std::process::Command::new("cmd.exe")
            .raw_arg(r#"/c "ping -n 3 127.0.0.1 >nul & start "" charmap.exe""#)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("cmd starts");
        let mut tree: GameTree = GameTree::default();
        let seen: Option<(AppId, Vec<u32>)> = tree.update(&parents(), &[(launcher.id(), GAME)], process::start_time);
        assert_eq!(seen, Some((GAME, vec![launcher.id()])));
        std::thread::sleep(std::time::Duration::from_secs(6));
        let processes: Vec<(u32, u32)> = parents();
        assert!(!processes.iter().any(|&(pid, _): &(u32, u32)| pid == launcher.id()), "the launcher closed");
        let (game, pids): (AppId, Vec<u32>) = tree.update(&processes, &[], process::start_time).expect("game");
        println!("game processes after the launcher closed: {pids:?}");
        assert_eq!(game, GAME);
        assert!(!pids.is_empty());
        for pid in pids {
            let _ = std::process::Command::new("taskkill").args(["/pid", &pid.to_string(), "/f"]).status();
        }
    }
}
