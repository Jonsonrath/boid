//! `runkit-gui`: desktop frontend of runkit (Dioxus). It never becomes root: privileged steps are
//! sent to `runkit-helper` through pkexec (docs/SECURITY.md section 7).

mod app;
mod bridge;
mod keys;
mod prefs;
mod snapshots;
mod state;
mod theme;
mod views;
mod xbps;

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dioxus::desktop::Config as WindowConfig;
use dioxus::desktop::tao::dpi::LogicalSize;
use dioxus::desktop::tao::event::Event as TaoEvent;
use dioxus::desktop::tao::window::WindowBuilder;
use runkit_core::{CommandRunner, Config, Paths, RealRunner, Request, read_bounded, spawn};

use crate::app::{App, Launch};

const CSS: &str = include_str!("../assets/app.css");
/// Sets `--mx/--my` on the hovered `.btn`/`.row` (one delegated listener, no Rust re-render);
/// does nothing unless the root has the `glow` effect.
const POINTER_JS: &str = "<script>(function(){if(matchMedia('(prefers-reduced-motion: reduce)').matches)return;\
document.addEventListener('pointermove',function(e){var t=e.target.closest&&e.target.closest('.btn,.row');\
if(!t)return;var a=t.closest('.app');if(!a||(' '+a.dataset.effects+' ').indexOf(' glow ')<0)return;\
var r=t.getBoundingClientRect();t.style.setProperty('--mx',(e.clientX-r.left)+'px');\
t.style.setProperty('--my',(e.clientY-r.top)+'px');},{passive:true});})();</script>";
/// The `target` effect: one ring element springs to the hovered control (damped spring on
/// x/y/width/height, one rAF loop that stops when settled). Re-checks the root's `data-effects`,
/// reduced motion and pointer type on every pointerover, so live theme switches work. The same
/// script adds `.theming` to the root for 220 ms when `data-theme` changes (colour crossfade).
const FX_JS: &str = "<script>(function(){var SEL='.nav-item,.btn,.row,.chip,.stat',W=25;\
var rm=matchMedia('(prefers-reduced-motion: reduce)'),fine=matchMedia('(hover: hover) and (pointer: fine)');\
var ring,cur,raf,last,p={x:0,y:0,w:0,h:0,o:0},v={x:0,y:0,w:0,h:0},g={x:0,y:0,w:0,h:0,o:0};\
function on(){var a=document.querySelector('.app');return a&&!rm.matches&&fine.matches&&(' '+a.dataset.effects+' ').indexOf(' target ')>=0?a:null;}\
function paint(){ring.style.width=p.w+'px';ring.style.height=p.h+'px';\
ring.style.transform='translate('+p.x+'px,'+p.y+'px)';ring.style.opacity=p.o;}\
function step(t){var dt=Math.min((t-last)/1000,0.032);last=t;var rest=true,k;\
for(k in v){var z=k==='w'||k==='h'?1:0.9;v[k]+=(-W*W*(p[k]-g[k])-2*z*W*v[k])*dt;p[k]+=v[k]*dt;\
if(Math.abs(p[k]-g[k])>0.1||Math.abs(v[k])>0.1)rest=false;}\
p.o+=(g.o-p.o)*(1-Math.exp(-dt*18));if(Math.abs(g.o-p.o)>0.01)rest=false;\
if(rest){for(k in v){p[k]=g[k];v[k]=0;}p.o=g.o;}paint();raf=rest?0:requestAnimationFrame(step);}\
function go(){if(!raf){last=performance.now();raf=requestAnimationFrame(step);}}\
function aim(t){var r=t.getBoundingClientRect(),s=getComputedStyle(t),first=g.o===0;\
g.x=r.left-3;g.y=r.top-3;g.w=r.width+6;g.h=r.height+6;g.o=1;ring.style.borderRadius=s.borderRadius;\
if(first){p.x=g.x;p.y=g.y;p.w=g.w;p.h=g.h;v.x=v.y=v.w=v.h=0;}go();}\
function hide(){if(ring){g.o=0;cur=null;go();}}\
document.addEventListener('pointerover',function(e){var a=on();if(!a){if(ring){ring.style.opacity=0;g.o=p.o=0;cur=null;}return;}\
if(!ring){ring=document.createElement('div');ring.className='fx-target';ring.setAttribute('aria-hidden','true');a.appendChild(ring);}\
var t=e.target.closest&&e.target.closest(SEL);\
if(!t||t.disabled||t.getAttribute('aria-disabled')==='true'){hide();return;}\
if(t!==cur){cur=t;aim(t);}},{passive:true});\
document.addEventListener('pointerout',function(e){if(!e.relatedTarget)hide();},{passive:true});\
document.addEventListener('scroll',function(){if(cur&&cur.isConnected)aim(cur);else hide();},{capture:true,passive:true});\
var th=document.documentElement;new MutationObserver(function(){var a=document.querySelector('.app');\
if(!a||rm.matches)return;a.classList.add('theming');clearTimeout(a.__rkT);\
a.__rkT=setTimeout(function(){a.classList.remove('theming');},220);}).observe(th,{subtree:true,attributes:true,attributeFilter:['data-theme','data-scheme']});\
})();</script>";
/// The `highlight` effect: one pill per group (sidebar nav, toolbar, segmented control) that glides
/// to the hovered item (transform + size transition in CSS) and fades out when the pointer leaves
/// the group. Re-checks the root's `data-effects`, reduced motion and pointer type on every event.
const GLIDE_JS: &str = r#"<script>(function(){var SEL='.nav-item,.topbar .btn,.seg-btn',GRP='.nav,.topbar,.seg';
var rm=matchMedia('(prefers-reduced-motion: reduce)'),fine=matchMedia('(hover: hover) and (pointer: fine)');
function on(){var a=document.querySelector('.app');return a&&!rm.matches&&fine.matches&&(' '+a.dataset.effects+' ').indexOf(' highlight ')>=0;}
function pill(g,make){var p=g.querySelector(':scope>.fx-glide');
if(!p&&make){p=document.createElement('div');p.className='fx-glide';p.setAttribute('aria-hidden','true');
p.addEventListener('transitionend',function(e){if(e.propertyName==='opacity'&&p.style.opacity==='0')p.dataset.on='';});g.appendChild(p);}return p;}
function place(p,t,g){var r=t.getBoundingClientRect(),q=g.getBoundingClientRect();
p.style.width=r.width+'px';p.style.height=r.height+'px';
p.style.transform='translate('+(r.left-q.left-g.clientLeft+g.scrollLeft)+'px,'+(r.top-q.top-g.clientTop+g.scrollTop)+'px)';}
function reaim(){document.querySelectorAll('.fx-glide').forEach(function(p){var t=p.__t,g=p.parentNode;
if(p.dataset.on!=='1'||!t)return;if(!t.isConnected||!on()){p.style.opacity='0';return;}
p.style.transition='none';place(p,t,g);void p.offsetWidth;p.style.transition='';});}
document.addEventListener('pointerover',function(e){if(!on())return;
var t=e.target.closest&&e.target.closest(SEL),g=e.target.closest&&e.target.closest(GRP);if(!g)return;
if(!t||t.disabled||t.getAttribute('aria-disabled')==='true'){var o=pill(g,false);if(o)o.style.opacity='0';return;}
var p=pill(g,true),first=p.dataset.on!=='1';
if(first)p.style.transition='none';
place(p,t,g);p.__t=t;
if(first){void p.offsetWidth;p.style.transition='';}
p.dataset.on='1';p.style.opacity='1';},{passive:true});
document.addEventListener('pointerout',function(e){var g=e.target.closest&&e.target.closest(GRP);
if(!g||(e.relatedTarget&&g.contains(e.relatedTarget)))return;
var p=pill(g,false);if(p)p.style.opacity='0';},{passive:true});
document.addEventListener('scroll',reaim,{capture:true,passive:true});addEventListener('resize',reaim,{passive:true});})();</script>"#;
/// Tab stays inside an open dialog (the dialog markup is only present while it is open).
const TRAP_JS: &str = "<script>document.addEventListener('keydown',function(e){if(e.key!=='Tab')return;\
var d=document.querySelector('.dialog');if(!d)return;\
var f=d.querySelectorAll('button,input,[href],[tabindex]:not([tabindex=\"-1\"])');if(!f.length)return;\
var a=f[0],z=f[f.length-1],c=document.activeElement;\
if(!d.contains(c)){e.preventDefault();a.focus();}\
else if(e.shiftKey&&c===a){e.preventDefault();z.focus();}\
else if(!e.shiftKey&&c===z){e.preventDefault();a.focus();}},true);</script>";
/// A focused button that goes away with its page takes the focus with it, and no key would reach
/// the app any more: hand the focus to the app.
const KEEP_FOCUS_JS: &str = "<script>new MutationObserver(function(){var a=document.querySelector('.app');\
if(a&&document.activeElement===document.body)a.focus({preventScroll:true});})\
.observe(document.documentElement,{childList:true,subtree:true});</script>";
/// The keys of the list (Enter: details) must not take Enter or Space away from a button that has
/// the focus: on the Services page such a key stays with the button and is not passed on to the app.
const BUTTON_KEYS_JS: &str = "<script>window.addEventListener('keydown',function(e){\
if((e.key===' '||e.key==='Enter')&&document.querySelector('.svc-table')&&e.target.closest\
&&e.target.closest('button,input[type=checkbox]'))e.stopPropagation();},true);</script>";
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

const HELP: &str = "\
runkit-gui: manage runit services in a desktop window

Usage: runkit-gui [OPTIONS]

Options:
  --root PATH         use PATH as the filesystem root (testing); disables privileged actions
  --config PATH       read this config file instead of ~/.config/runkit/config.toml
  -h, --help          show this help
  -V, --version       show the version

runkit-gui refuses to run as root. Actions that need administrator rights are authorised one
at a time through polkit and run by runkit-helper; without it, use the terminal UI (runkit).
";

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    root: Option<PathBuf>,
    config: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
enum Cli {
    Run(Args),
    Help,
    Version,
}

/// Hand-parsed flags: `--flag VALUE` or `--flag=VALUE`.
fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    let mut out = Args::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg, None),
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(Cli::Help),
            "-V" | "--version" => return Ok(Cli::Version),
            "--root" | "--config" => {
                let v = inline
                    .or_else(|| it.next())
                    .ok_or_else(|| format!("{flag} needs a value"))?;
                match flag.as_str() {
                    "--root" if v.starts_with('/') => out.root = Some(v.into()),
                    "--root" => return Err("--root must be an absolute path".into()),
                    _ => out.config = Some(v.into()),
                }
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(Cli::Run(out))
}

/// The process owner of `/proc/self` is the effective uid on Linux.
fn is_root() -> bool {
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

fn load_config(args: &Args, paths: &Paths) -> Result<Config, String> {
    match &args.config {
        Some(p) => {
            let bytes = read_bounded(p, runkit_core::paths::CONFIG_MAX)
                .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
            let text = String::from_utf8(bytes).map_err(|_| "config is not UTF-8".to_string())?;
            Config::parse(&text, &paths.home).map_err(|e| e.to_string())
        }
        None => Config::load(paths).map_err(|e| e.to_string()),
    }
}

fn main() {
    match parse_args(std::env::args().skip(1)) {
        Ok(Cli::Help) => print!("{HELP}"),
        Ok(Cli::Version) => println!("runkit-gui {}", env!("CARGO_PKG_VERSION")),
        Ok(Cli::Run(args)) => {
            if let Err(e) = run(args) {
                eprintln!("runkit-gui: {e}");
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("runkit-gui: {e}\nTry 'runkit-gui --help'.");
            std::process::exit(2);
        }
    }
}

fn run(args: Args) -> Result<(), String> {
    if is_root() && args.root.is_none() {
        return Err("refusing to run as root: start runkit-gui as your user".into());
    }
    let paths = Paths::new(args.root.as_deref().unwrap_or(std::path::Path::new("/")));
    let cfg = load_config(&args, &paths)?;

    let runner: Arc<dyn CommandRunner> = Arc::new(RealRunner);
    let engine = spawn(state::engine_config(&cfg), paths.clone(), runner);
    let tx = engine.tx.clone();
    let (events, done) = bridge::forward(engine.rx);
    let gui_prefs = paths.config_dir.join("gui.toml");
    let prefs = prefs::load(&gui_prefs);
    let (r, g, b) = theme::window_bg(theme::resolve(prefs.theme), prefs.mode);
    let launch = Launch {
        tx: tx.clone(),
        events: Arc::new(Mutex::new(Some(events))),
        cfg,
        paths,
        config_override: args.config.is_some(),
        prefs,
        gui_prefs,
    };

    // `launch` never returns: stop the engine when the event loop is destroyed.
    let window = WindowBuilder::new()
        .with_title("Runkit")
        .with_inner_size(LogicalSize::new(1200.0, 780.0))
        .with_min_inner_size(LogicalSize::new(640.0, 400.0));
    let cfg = WindowConfig::new()
        .with_window(window)
        .with_menu(None)
        // The default menu offers Reload, which would drop the UI state.
        .with_disable_context_menu(true)
        .with_background_color((r, g, b, 0xff))
        .with_custom_head(format!(
            "<style>{CSS}</style>{POINTER_JS}{FX_JS}{GLIDE_JS}{TRAP_JS}{KEEP_FOCUS_JS}{BUTTON_KEYS_JS}"
        ))
        .with_custom_event_handler(move |ev, _| {
            if matches!(ev, TaoEvent::LoopDestroyed) {
                // a running xbps-src build must not outlive the window
                bridge::cancel_build();
                let _ = tx.send(Request::Shutdown);
                let _ = done.recv_timeout(SHUTDOWN_WAIT);
            }
        });
    dioxus::LaunchBuilder::desktop()
        .with_cfg(cfg)
        .with_context(launch)
        .launch(App);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Cli, String> {
        parse_args(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn flags() {
        assert_eq!(p(&["-h"]), Ok(Cli::Help));
        assert_eq!(p(&["--version"]), Ok(Cli::Version));
        assert_eq!(
            p(&["--root=/x", "--config", "/c.toml"]),
            Ok(Cli::Run(Args {
                root: Some("/x".into()),
                config: Some("/c.toml".into())
            }))
        );
        assert!(p(&["--root", "rel"]).is_err());
        assert!(p(&["--config"]).is_err());
        assert!(
            p(&["--escalate", "sudo"]).is_err(),
            "the GUI has no escalator option"
        );
    }
}
