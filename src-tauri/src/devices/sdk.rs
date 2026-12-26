//! The installed avdmanager launcher's JVM entry point. Do not evaluate .bat
//! files or pass device names through a command shell.
use super::Target;
use std::{
    fs, io::Read, path::{Path, PathBuf}, process::{Command, Stdio},
    sync::mpsc, time::{Duration, Instant},
};

const MISSING:&str="Android SDK Command-line Tools (latest) and a compatible JDK are required for AVD removal.";
const INVALID:&str="The Android SDK did not confirm a unique device ID and data path. Check this AVD in Android Studio.";
const FAILED:&str="Could not verify the Android SDK list. Check Command-line Tools and JAVA_HOME, then refresh devices.";
const TIMEOUT:&str="Android SDK timed out. Refresh devices and check both locations before trying again.";

#[derive(Debug,PartialEq)]
pub(super) struct Sdk {
    java:PathBuf,
    root:PathBuf,
}

fn available(path:&Path)->bool{
    path.is_absolute() && !path.to_string_lossy().starts_with(r"\\")
        && !path.to_string_lossy().starts_with("//")
        && path.is_file() && dunce::canonicalize(path).is_ok_and(|p|p==path)
}

impl Sdk {
    pub(super) fn installed(home:&Path)->Result<Self,String>{
        let (_,roots)=crate::devices::paths(home);
        let root=roots.into_iter().find(|root|{
            let tools=root.join("cmdline-tools/latest");
            available(&tools.join("lib/avdmanager-classpath.jar"))
                && available(&tools.join(if cfg!(windows) {"bin/avdmanager.bat"} else {"bin/avdmanager"}))
        }).ok_or(MISSING)?;
        let mut candidates:Vec<PathBuf>=std::env::var_os("JAVA_HOME").map(PathBuf::from).into_iter().collect();
        #[cfg(windows)]
        if let Some(program_files)=std::env::var_os("ProgramFiles"){
            candidates.push(PathBuf::from(program_files).join("Android/Android Studio/jbr"));
        }
        #[cfg(target_os="macos")]
        candidates.push(PathBuf::from("/Applications/Android Studio.app/Contents/jbr/Contents/Home"));
        let java=candidates.into_iter().map(|p|p.join(if cfg!(windows){"bin/java.exe"}else{"bin/java"}))
            .find(|p|available(p)).ok_or(MISSING)?;
        Ok(Self{java,root})
    }

    fn command(&self,home:&Path)->Command{
        let tools=self.root.join("cmdline-tools/latest");
        let mut cmd=Command::new(&self.java);
        #[cfg(windows)] {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.current_dir(&tools).env_clear();
        for key in ["HOME","USERPROFILE","SystemRoot","TEMP","TMP","TMPDIR","APPDATA","LOCALAPPDATA"] {
            if let Some(value)=std::env::var_os(key){cmd.env(key,value);}
        }
        cmd.env("ANDROID_HOME",&self.root).env("ANDROID_SDK_ROOT",&self.root)
            .env("ANDROID_AVD_HOME",home)
            .arg(format!("-Dcom.android.sdkmanager.toolsdir={}",tools.display()))
            .args(["-Dfile.encoding=UTF-8","-Duser.language=en","-Duser.country=US","-classpath"])
            .arg(tools.join("lib/avdmanager-classpath.jar"))
            .arg("com.android.sdklib.tool.AvdManagerCli")
            .stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped());
        cmd
    }
}

fn output(cmd:&mut Command)->Result<String,String>{
    const MAX:u64=1024*1024;
    let mut child=cmd.spawn().map_err(|_|FAILED)?;
    let stdout=child.stdout.take().ok_or(FAILED)?;
    let (tx,rx)=mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes=Vec::new();
        let result=stdout.take(MAX+1).read_to_end(&mut bytes)
            .ok().filter(|n|*n<=MAX as usize).and_then(|_|String::from_utf8(bytes).ok());
        let _=tx.send(result);
    });
    let deadline=Instant::now()+Duration::from_secs(30);
    loop{
        match child.try_wait(){
            Ok(Some(status)) if status.success()=>break,
            Ok(Some(_))=>return Err(FAILED.into()),
            Ok(None) if Instant::now()<deadline=>std::thread::sleep(Duration::from_millis(50)),
            _=>{let _=child.kill();let _=child.wait();return Err(TIMEOUT.into())}
        }
    }
    rx.recv_timeout(Duration::from_secs(1)).map_err(|_|TIMEOUT)?.ok_or_else(||FAILED.into())
}

pub(super) trait Manager {
    fn list(&self,home:&Path)->Result<String,String>;
    fn delete(&self,home:&Path,id:&str)->Result<(),String>;
}

impl Manager for Sdk {
    fn list(&self,home:&Path)->Result<String,String>{
        output(self.command(home).args(["list","avd"]))
    }
    fn delete(&self,home:&Path,id:&str)->Result<(),String>{
        output(self.command(home).args(["delete","avd","-n",id])).map(|_|())
    }
}

pub(super) fn verify(manager:&impl Manager,target:&Target,present:bool)->Result<(),String>{
    let list=manager.list(target.descriptor.parent().ok_or(INVALID)?)?;
    let mut header=false;
    let mut pending=None;
    let mut count=0;
    for line in list.lines().map(str::trim) {
        if line=="Available Android Virtual Devices:" {header=true;continue;}
        if line.contains("could not be loaded") || line.starts_with("Error:"){return Err(INVALID.into())}
        if let Some(name)=line.strip_prefix("Name:"){
            if !header || pending.is_some() || name.trim().is_empty(){return Err(INVALID.into())}
            pending=Some(name.trim());
        }
        if let Some(path)=line.strip_prefix("Path:"){
            let name=pending.take().ok_or(INVALID)?;
            let path=Path::new(path.trim());
            if !path.is_absolute(){return Err(INVALID.into())}
            let canonical=dunce::canonicalize(path).map_err(|_|INVALID)?;
            if name.eq_ignore_ascii_case(&target.id) || canonical.starts_with(&target.path) || target.path.starts_with(&canonical) {
                if name!=target.id || canonical!=target.path || path!=target.path {return Err(INVALID.into())}
                count+=1;
            }
        }
    }
    if !header || pending.is_some() || count!=usize::from(present){return Err(INVALID.into())}
    if !present && [&target.descriptor,&target.path].iter().any(|p|
        !fs::symlink_metadata(p).is_err_and(|e|e.kind()==std::io::ErrorKind::NotFound)){
        return Err(INVALID.into())
    }
    Ok(())
}
