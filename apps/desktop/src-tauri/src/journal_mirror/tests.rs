use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{JournalWindow, MirrorTally, journal_folder, reconcile, render_day};
use crate::ipc::journal::{
    UiJournalDay, UiJournalEntry, UiJournalMarket, UiJournalReview, UiJournalSymbol,
};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn create(label: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = testkit::canonical_temp_dir()
            .expect("임시 루트")
            .join(format!(
                "sc-journal-mirror-{label}-{}-{seq}",
                std::process::id()
            ));
        fs::create_dir_all(&dir).expect("임시 폴더");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

fn entry(id: &str, time: &str, text: &str) -> UiJournalEntry {
    UiJournalEntry {
        id: id.to_owned(),
        text: text.to_owned(),
        written_at: format!("2026-12-10T{time}:00+09:00"),
        symbols: Vec::new(),
        reviews: Vec::new(),
    }
}

fn day(date: &str, entries: Vec<UiJournalEntry>) -> UiJournalDay {
    UiJournalDay {
        date: format!("{date}T00:00:00+09:00"),
        entries,
    }
}

fn files(days: &[UiJournalDay]) -> Vec<(String, String)> {
    days.iter()
        .map(|one| render_day(one).expect("파일"))
        .collect()
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .expect("목록")
        .map(|item| {
            item.expect("항목")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    found.sort();
    found
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).expect("권한").permissions().mode() & 0o777
}

#[test]
fn day_renders_notes_in_order_with_linked_instruments_and_reviews() {
    let mut first = entry(
        "1",
        "09:12",
        "장 초반에 급하게 사고 싶었지만 신호를 기다렸다.",
    );
    first.reviews.push(UiJournalReview {
        id: String::from("7"),
        text: String::from("기다린 판단은 원칙과 맞습니다."),
        written_at: String::from("2026-12-10T22:00:05+09:00"),
    });
    let mut second = entry("2", "15:48", "삼성전자와 069500 부터 본다.\n둘째 줄");
    second.symbols = vec![
        UiJournalSymbol {
            symbol: String::from("005930"),
            market: UiJournalMarket::Kr,
            name: String::from("삼성전자"),
        },
        UiJournalSymbol {
            symbol: String::from("069500"),
            market: UiJournalMarket::Kr,
            name: String::from("KODEX 200"),
        },
    ];
    let (name, content) = render_day(&day("2026-12-10", vec![first, second])).expect("파일");
    assert_eq!(name, "2026-12-10.md");
    assert_eq!(
        content,
        "# 2026-12-10 투자 일지\n\n> 앱이 투자 일지를 저장할 때마다 다시 쓰는 읽기 전용 사본입니다. 여기서 고쳐도 다음 저장 때 덮어씁니다.\n\n## 09:12\n\n장 초반에 급하게 사고 싶었지만 신호를 기다렸다.\n\n### AI 리뷰 (22:00)\n\n기다린 판단은 원칙과 맞습니다.\n\n## 15:48\n\n삼성전자와 069500 부터 본다.\n둘째 줄\n\n종목: 삼성전자(005930), KODEX 200(069500)\n"
    );
}

#[test]
fn reconcile_writes_private_files_in_a_private_unindexed_folder_once() {
    let temp = TempDir::create("write");
    let dir = journal_folder(&temp.0);
    assert_eq!(dir, temp.0.join("journal"));
    let days = vec![
        day("2026-12-11", vec![entry("3", "20:15", "환율")]),
        day("2026-12-10", vec![entry("1", "09:12", "신호")]),
    ];
    let first = reconcile(&dir, &files(&days), JournalWindow::Complete).expect("맞추기");
    assert_eq!(
        first,
        MirrorTally {
            written: 2,
            removed: 0
        }
    );
    assert_eq!(
        names(&dir),
        vec![".metadata_never_index", "2026-12-10.md", "2026-12-11.md"]
    );
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("2026-12-10.md")), 0o600);
    let again = reconcile(&dir, &files(&days), JournalWindow::Complete).expect("다시");
    assert_eq!(again, MirrorTally::default());
    fs::write(dir.join("2026-12-10.md"), "밖에서 고친 글").expect("밖 편집");
    let restored = reconcile(&dir, &files(&days), JournalWindow::Complete).expect("복원");
    assert_eq!(
        restored,
        MirrorTally {
            written: 1,
            removed: 0
        }
    );
    assert_eq!(
        fs::read_to_string(dir.join("2026-12-10.md")).expect("읽기"),
        files(&days)[1].1
    );
}

#[test]
fn emptied_days_are_removed_and_other_files_are_left_alone() {
    let temp = TempDir::create("remove");
    let dir = journal_folder(&temp.0);
    let days = vec![
        day("2026-12-11", vec![entry("3", "20:15", "환율")]),
        day("2026-12-10", vec![entry("1", "09:12", "신호")]),
    ];
    reconcile(&dir, &files(&days), JournalWindow::Complete).expect("처음");
    fs::write(dir.join("notes.md"), "다른 파일").expect("다른 파일");
    fs::write(dir.join("2026-12-1.md"), "이름이 다른 파일").expect("다른 이름");
    let left = vec![days[0].clone()];
    let tally = reconcile(&dir, &files(&left), JournalWindow::Complete).expect("지움");
    assert_eq!(
        tally,
        MirrorTally {
            written: 0,
            removed: 1
        }
    );
    assert_eq!(
        names(&dir),
        vec![
            ".metadata_never_index",
            "2026-12-1.md",
            "2026-12-11.md",
            "notes.md"
        ]
    );
    let none = reconcile(&dir, &[], JournalWindow::Complete).expect("모두 지움");
    assert_eq!(
        none,
        MirrorTally {
            written: 0,
            removed: 1
        }
    );
}

#[test]
fn full_window_leaves_the_oldest_read_day_and_older_files_untouched() {
    let temp = TempDir::create("full");
    let dir = journal_folder(&temp.0);
    fs::create_dir_all(&dir).expect("폴더");
    fs::write(dir.join("2026-12-01.md"), "창 밖의 날").expect("오래된 날");
    fs::write(dir.join("2026-12-10.md"), "창 끝의 날 전체").expect("창 끝");
    fs::write(dir.join("2026-12-11.md"), "지운 날").expect("지운 날");
    let days = vec![
        day("2026-12-12", vec![entry("9", "08:00", "오늘")]),
        day("2026-12-10", vec![entry("5", "23:00", "창 끝의 날 일부")]),
    ];
    let tally = reconcile(&dir, &files(&days), JournalWindow::Full).expect("맞추기");
    assert_eq!(
        tally,
        MirrorTally {
            written: 1,
            removed: 1
        }
    );
    assert_eq!(
        names(&dir),
        vec![
            ".metadata_never_index",
            "2026-12-01.md",
            "2026-12-10.md",
            "2026-12-12.md"
        ]
    );
    assert_eq!(
        fs::read_to_string(dir.join("2026-12-10.md")).expect("읽기"),
        "창 끝의 날 전체"
    );
    assert_eq!(
        fs::read_to_string(dir.join("2026-12-01.md")).expect("읽기"),
        "창 밖의 날"
    );
}

#[test]
fn symlinked_folder_or_day_file_is_refused() {
    let temp = TempDir::create("link");
    let elsewhere = temp.0.join("elsewhere");
    fs::create_dir_all(&elsewhere).expect("다른 폴더");
    let linked = temp.0.join("journal");
    symlink(&elsewhere, &linked).expect("폴더 링크");
    let days = vec![day("2026-12-10", vec![entry("1", "09:12", "신호")])];
    reconcile(&linked, &files(&days), JournalWindow::Complete).expect_err("폴더 링크 거부");
    assert_eq!(names(&elsewhere), Vec::<String>::new());

    let other = TempDir::create("link-file");
    let dir = journal_folder(&other.0);
    fs::create_dir_all(&dir).expect("폴더");
    let target = other.0.join("target.md");
    fs::write(&target, "그대로").expect("대상");
    symlink(&target, dir.join("2026-12-10.md")).expect("파일 링크");
    reconcile(&dir, &files(&days), JournalWindow::Complete).expect_err("파일 링크 거부");
    assert_eq!(fs::read_to_string(&target).expect("읽기"), "그대로");
}
