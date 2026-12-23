//! Задачи планировщика Windows: запуск программы при входе и подбор по расписанию. Имена те же, что у версии на C#.
use super::lang::t;
use super::sys::{random_name, run};
use super::folder_acl;
use std::path::Path;

pub const DAYS: [&str; 8] = ["DAILY", "MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// Программа с Windows, сразу в трее.
    Logon,
    /// Подбор: день из `DAYS` и время «04:00».
    Pick { day: String, time: String },
}

impl Task {
    pub fn name(&self) -> &'static str {
        match self {
            Task::Logon => "ZapretGUI",
            Task::Pick { .. } => "ZapretGUI scheduled test",
        }
    }

    pub fn exists(&self) -> bool {
        run("schtasks.exe", &format!("/Query /TN \"{}\"", self.name())) == Some(0)
    }

    pub fn set(&self, on: bool, exe: &Path) -> Result<(), String> {
        let fail = || t("Планировщик Windows не принял задачу", "Windows Task Scheduler refused the task").to_string();
        let done = |args: &str| if run("schtasks.exe", args) == Some(0) { Ok(()) } else { Err(fail()) };
        if !on {
            return if self.exists() { done(&format!("/Delete /F /TN \"{}\"", self.name())) } else { Ok(()) };
        }
        // задача запускает программу с наивысшими правами без вопроса — её файл не должны менять посторонние
        if let Some(who) = folder_acl::app_writable_by(exe) {
            return Err(format!(
                "{}{who}{}",
                t("Программа лежит в папке, которую могут менять программы без прав администратора (", "The app is in a folder that programs without admin rights can change ("),
                t(
                    "). Задача с наивысшими правами отсюда была бы небезопасной. Перенесите ZapretGUI.exe в папку zapret и включите снова.",
                    "). A task with the highest privileges from here would be unsafe. Move ZapretGUI.exe to the zapret folder and turn it on again.",
                )
            ));
        }
        match self {
            Task::Pick { day, time } => done(&pick_args(self.name(), day, time, exe)),
            Task::Logon => {
                // XML — рядом с программой (её папку меняют только администраторы), а не в TEMP, где файл успели бы подменить
                let user = folder_acl::current_user().ok_or_else(fail)?;
                let xml = exe.with_file_name(format!(".zapretgui-task-{}.xml", random_name()));
                let text = logon_xml(&user, exe);
                let bytes: Vec<u8> = std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
                std::fs::write(&xml, bytes).map_err(|e| e.to_string())?;
                let r = done(&format!("/Create /F /TN {} /XML \"{}\"", self.name(), xml.display()));
                let _ = std::fs::remove_file(&xml);
                r
            }
        }
    }
}

pub fn pick_args(name: &str, day: &str, time: &str, exe: &Path) -> String {
    let when = if day == "DAILY" { "/SC DAILY".into() } else { format!("/SC WEEKLY /D {day}") };
    format!(r#"/Create /F /TN "{name}" {when} /ST {time} /RL HIGHEST /TR "\"{}\" --scheduled-pick""#, exe.display())
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

pub fn logon_xml(user: &str, exe: &Path) -> String {
    let (user, dir) = (xml(user), xml(&exe.parent().unwrap_or(exe).to_string_lossy()));
    let exe = xml(&exe.to_string_lossy());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
         <Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
         <RegistrationInfo><Description>Zapret GUI</Description></RegistrationInfo>\r\n\
         <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId><Delay>PT5S</Delay></LogonTrigger></Triggers>\r\n\
         <Principals><Principal id=\"Author\"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>\r\n\
         <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\
         <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>7</Priority></Settings>\r\n\
         <Actions Context=\"Author\"><Exec><Command>{exe}</Command><Arguments>--tray</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>\r\n\
         </Task>\r\n"
    )
}
