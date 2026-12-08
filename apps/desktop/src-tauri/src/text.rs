// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! The shell's own words: the menu-bar (notification-area) menu and the
//! native dialogs, in the system's language (the screens pick theirs in
//! Settings). The screens' eight languages; any other is English.

use std::sync::OnceLock;

pub struct Words {
    pub starting: &'static str,
    pub running: &'static str,
    pub syncing: fn(&str) -> String,
    pub stopped: &'static str,
    /// Put before why the data center stopped or could not start.
    pub error: &'static str,
    pub open: &'static str,
    pub quit: &'static str,
    pub start_failed: &'static str,
    /// Put before the path of the data center's log.
    pub log: &'static str,
    pub cli_title: &'static str,
    pub cli_body: &'static str,
    pub install: &'static str,
    pub not_now: &'static str,
    pub update_title: &'static str,
    pub update_body: &'static str,
    pub restart: &'static str,
    pub later: &'static str,
    /// The system notification of an invite that arrived while the window
    /// was away, worded as the screens word it: who, and to which collection.
    pub invited: fn(&str, &str) -> String,
    /// Of an invite to use someone's computer.
    pub lends: fn(&str) -> String,
    /// Of several at once.
    pub new_invites: fn(usize) -> String,
    /// Under it: where they are answered.
    pub invite_where: &'static str,
}

static EN: Words = Words {
    starting: "Starting…",
    running: "Running",
    syncing: |name| format!("Syncing {name}"),
    stopped: "Data center stopped",
    error: "Error: ",
    open: "Open Oikome",
    quit: "Quit Oikome",
    start_failed: "Oikome Couldn’t Start",
    log: "Log: ",
    cli_title: "Install Command-Line Tool?",
    cli_body: "Install the `oikome` command so you can use Oikome in a terminal. You can also install it later in Settings.",
    install: "Install",
    not_now: "Not Now",
    update_title: "Restart to Update",
    update_body: "A new version of Oikome has been downloaded. Restart Oikome now to finish updating?",
    restart: "Restart",
    later: "Later",
    invited: |from, space| format!("{from} invited you to \u{201c}{space}\u{201d}"),
    lends: |from| format!("{from} lends you their computer"),
    new_invites: |n| format!("{n} new invites"),
    invite_where: "Accept or decline under Sharing.",
};

static ZH_HANS: Words = Words {
    starting: "正在启动…",
    running: "运行中",
    syncing: |name| format!("正在同步 {name}"),
    stopped: "数据中心已停止",
    error: "出错：",
    open: "打开 Oikome",
    quit: "退出 Oikome",
    start_failed: "Oikome 无法启动",
    log: "日志：",
    cli_title: "要安装命令行工具吗？",
    cli_body: "安装 `oikome` 命令后，可以在终端中使用 Oikome。之后也可以在“设置”中安装。",
    install: "安装",
    not_now: "以后再说",
    update_title: "重启以更新",
    update_body: "Oikome 的新版本已下载。现在重启 Oikome 以完成更新吗？",
    restart: "重启",
    later: "稍后",
    invited: |from, space| format!("{from} 邀请你查看“{space}”"),
    lends: |from| format!("{from} 把电脑借给你"),
    new_invites: |n| format!("{n} 个新邀请"),
    invite_where: "可以在“分享”中接受或拒绝。",
};

static ZH_HANT: Words = Words {
    starting: "正在啟動…",
    running: "執行中",
    syncing: |name| format!("正在同步 {name}"),
    stopped: "資料中心已停止",
    error: "錯誤：",
    open: "打開 Oikome",
    quit: "結束 Oikome",
    start_failed: "Oikome 無法啟動",
    log: "記錄：",
    cli_title: "要安裝命令列工具嗎？",
    cli_body: "安裝 `oikome` 指令後，可以在終端機中使用 Oikome。之後也可以在「設定」中安裝。",
    install: "安裝",
    not_now: "稍後再說",
    update_title: "重新啟動以更新",
    update_body: "Oikome 的新版本已下載。現在重新啟動 Oikome 以完成更新嗎？",
    restart: "重新啟動",
    later: "稍後",
    invited: |from, space| format!("{from} 邀請你查看「{space}」"),
    lends: |from| format!("{from} 把電腦借給你"),
    new_invites: |n| format!("{n} 個新邀請"),
    invite_where: "可以在「分享」中接受或拒絕。",
};

static JA: Words = Words {
    starting: "起動中…",
    running: "実行中",
    syncing: |name| format!("{name} を同期中"),
    stopped: "データセンターは停止しています",
    error: "エラー：",
    open: "Oikome を開く",
    quit: "Oikome を終了",
    start_failed: "Oikome を起動できませんでした",
    log: "ログ：",
    cli_title: "コマンドラインツールをインストールしますか？",
    cli_body: "`oikome` コマンドをインストールすると、ターミナルで Oikome を使えます。後で「設定」からインストールすることもできます。",
    install: "インストール",
    not_now: "後で",
    update_title: "再起動してアップデート",
    update_body: "Oikome の新しいバージョンをダウンロードしました。今すぐ Oikome を再起動してアップデートを完了しますか？",
    restart: "再起動",
    later: "後で",
    invited: |from, space| format!("{from} が「{space}」に招待しています"),
    lends: |from| format!("{from} がコンピュータを貸してくれています"),
    new_invites: |n| format!("新しい招待が {n} 件あります"),
    invite_where: "「共有」で承諾または辞退できます。",
};

static KO: Words = Words {
    starting: "시작하는 중…",
    running: "실행 중",
    syncing: |name| format!("{name} 동기화 중"),
    stopped: "데이터 센터가 중지됨",
    error: "오류: ",
    open: "Oikome 열기",
    quit: "Oikome 종료",
    start_failed: "Oikome를 시작할 수 없음",
    log: "로그: ",
    cli_title: "명령줄 도구를 설치할까요?",
    cli_body: "`oikome` 명령을 설치하면 터미널에서 Oikome를 사용할 수 있어요. 나중에 설정에서 설치할 수도 있어요.",
    install: "설치",
    not_now: "나중에",
    update_title: "재시동하여 업데이트",
    update_body: "Oikome의 새 버전을 다운로드했어요. 지금 Oikome를 재시동해 업데이트를 마칠까요?",
    restart: "재시동",
    later: "나중에",
    invited: |from, space| format!("{from} 님이 ‘{space}’ 컬렉션에 초대했어요"),
    lends: |from| format!("{from} 님이 컴퓨터를 빌려줘요"),
    new_invites: |n| format!("새 초대 {n}개"),
    invite_where: "공유 화면에서 수락하거나 거절하세요.",
};

static DE: Words = Words {
    starting: "Wird gestartet …",
    running: "Aktiv",
    syncing: |name| format!("Synchronisiere {name} …"),
    stopped: "Datenzentrum gestoppt",
    error: "Fehler: ",
    open: "Oikome öffnen",
    quit: "Oikome beenden",
    start_failed: "Oikome konnte nicht gestartet werden",
    log: "Protokoll: ",
    cli_title: "Befehlszeilenwerkzeug installieren?",
    cli_body: "Installiere den Befehl „oikome“, um Oikome im Terminal zu verwenden. Du kannst ihn auch später in den Einstellungen installieren.",
    install: "Installieren",
    not_now: "Nicht jetzt",
    update_title: "Zum Aktualisieren neu starten",
    update_body: "Eine neue Version von Oikome wurde geladen. Oikome jetzt neu starten, um die Aktualisierung abzuschließen?",
    restart: "Neu starten",
    later: "Später",
    invited: |from, space| format!("{from} hat dich zu „{space}“ eingeladen"),
    lends: |from| format!("{from} leiht dir einen Computer"),
    new_invites: |n| format!("{n} neue Einladungen"),
    invite_where: "Annehmen oder ablehnen kannst du unter Freigaben.",
};

static FR: Words = Words {
    starting: "Démarrage…",
    running: "En cours d’exécution",
    syncing: |name| format!("Synchronisation de {name}"),
    stopped: "Centre de données arrêté",
    error: "Erreur : ",
    open: "Ouvrir Oikome",
    quit: "Quitter Oikome",
    start_failed: "Impossible de démarrer Oikome",
    log: "Journal : ",
    cli_title: "Installer l’outil en ligne de commande ?",
    cli_body: "Installez la commande « oikome » pour utiliser Oikome dans un terminal. Vous pourrez aussi l’installer plus tard dans Réglages.",
    install: "Installer",
    not_now: "Plus tard",
    update_title: "Redémarrer pour mettre à jour",
    update_body: "Une nouvelle version d’Oikome a été téléchargée. Redémarrer Oikome maintenant pour terminer la mise à jour ?",
    restart: "Redémarrer",
    later: "Plus tard",
    invited: |from, space| format!("{from} vous invite à «\u{a0}{space}\u{a0}»"),
    lends: |from| format!("{from} vous prête son ordinateur"),
    new_invites: |n| format!("{n} nouvelles invitations"),
    invite_where: "À accepter ou refuser sur la page Partage.",
};

static RU: Words = Words {
    starting: "Запуск…",
    running: "Работает",
    syncing: |name| format!("Синхронизация: {name}"),
    stopped: "Центр данных остановлен",
    error: "Ошибка: ",
    open: "Открыть Oikome",
    quit: "Завершить Oikome",
    start_failed: "Не удалось запустить Oikome",
    log: "Журнал: ",
    cli_title: "Установить инструмент командной строки?",
    cli_body: "Установите команду «oikome», чтобы пользоваться Oikome в Терминале. Это также можно сделать позже в Настройках.",
    install: "Установить",
    not_now: "Не сейчас",
    update_title: "Перезапустить для обновления",
    update_body: "Новая версия Oikome загружена. Перезапустить Oikome сейчас, чтобы завершить обновление?",
    restart: "Перезапустить",
    later: "Позже",
    invited: |from, space| format!("{from} приглашает вас в коллекцию «{space}»"),
    lends: |from| format!("{from} одалживает вам компьютер"),
    new_invites: |n| format!("Новых приглашений: {n}"),
    invite_where: "Принять или отклонить можно в разделе «Общий доступ».",
};

pub fn words() -> &'static Words {
    static WORDS: OnceLock<&'static Words> = OnceLock::new();
    WORDS.get_or_init(|| {
        let tag = ["LC_ALL", "LC_MESSAGES"]
            .into_iter()
            .find_map(locale_variable)
            .or_else(system_language)
            .or_else(|| locale_variable("LANG"))
            .unwrap_or_default();
        for_tag(&tag)
    })
}

fn locale_variable(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty() && value != "C" && value != "POSIX")
}

/// The first of the languages picked in System Settings (Settings on
/// Windows): an app opened from Finder or at login has no `LANG`.
fn system_language() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "-g", "AppleLanguages"])
            .output()
            .ok()?;
        String::from_utf8(output.stdout)
            .ok()?
            .lines()
            .map(|line| line.trim().trim_matches(|c| matches!(c, '"' | ',' | ' ')))
            .find(|line| !line.is_empty() && *line != "(" && *line != ")")
            .map(str::to_string)
    }
    // The display languages picked in Settings, first one first: an app
    // opened from the Start menu has no `LANG` either.
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
        let mut count = 0_u32;
        let mut buffer = [0_u16; 512];
        let mut length = buffer.len() as u32;
        // SAFETY: `buffer` holds `length` characters; the call writes
        // null-separated names into it.
        let read = unsafe {
            GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &mut count,
                buffer.as_mut_ptr(),
                &mut length,
            )
        };
        if read == 0 {
            return None;
        }
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buffer[..end])).filter(|tag| !tag.is_empty())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    None
}

fn for_tag(tag: &str) -> &'static Words {
    let tag = tag.to_ascii_lowercase().replace('_', "-");
    let traditional = ["zh-hant", "zh-tw", "zh-hk", "zh-mo"];
    if traditional.iter().any(|prefix| tag.starts_with(prefix)) {
        &ZH_HANT
    } else if tag.starts_with("zh") {
        &ZH_HANS
    } else if tag.starts_with("ja") {
        &JA
    } else if tag.starts_with("ko") {
        &KO
    } else if tag.starts_with("de") {
        &DE
    } else if tag.starts_with("fr") {
        &FR
    } else if tag.starts_with("ru") {
        &RU
    } else {
        &EN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_and_posix_tags_pick_the_same_language() {
        assert!(std::ptr::eq(for_tag("zh-Hans-CN"), &ZH_HANS));
        assert!(std::ptr::eq(for_tag("zh_CN.UTF-8"), &ZH_HANS));
        assert!(std::ptr::eq(for_tag("zh-Hant-TW"), &ZH_HANT));
        assert!(std::ptr::eq(for_tag("zh_TW.UTF-8"), &ZH_HANT));
        assert!(std::ptr::eq(for_tag("ja-JP"), &JA));
        assert!(std::ptr::eq(for_tag("en-GB"), &EN));
        assert!(std::ptr::eq(for_tag("pt-BR"), &EN));
        assert!(std::ptr::eq(for_tag(""), &EN));
    }

    #[test]
    fn every_language_names_the_collection_being_synced() {
        for words in [&EN, &ZH_HANS, &ZH_HANT, &JA, &KO, &DE, &FR, &RU] {
            let status = (words.syncing)("Photos");
            assert!(status.contains("Photos"), "{status}");
            assert_ne!(status, "Photos");
        }
    }

    #[test]
    fn every_language_names_who_invited_and_to_what() {
        for words in [&EN, &ZH_HANS, &ZH_HANT, &JA, &KO, &DE, &FR, &RU] {
            let invited = (words.invited)("Alice", "brand-deals");
            assert!(
                invited.contains("Alice") && invited.contains("brand-deals"),
                "{invited}"
            );
            assert!((words.lends)("Alice").contains("Alice"));
            assert!((words.new_invites)(3).contains('3'));
        }
    }
}
