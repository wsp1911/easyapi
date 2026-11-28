use iced::{futures::channel::mpsc, window};

#[derive(Clone, Copy)]
pub enum Action {
    Show,
    Quit,
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub struct Tray {
    _icon: tray_icon::TrayIcon,
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub struct Tray;

#[cfg(any(target_os = "windows", target_os = "macos"))]
impl Tray {
    // Iced calls this on the main thread once the native window is open.
    pub fn new() -> Result<(Self, mpsc::UnboundedReceiver<Action>), String> {
        use tray_icon::{
            menu::{Menu, MenuEvent, MenuItem},
            Icon, TrayIconBuilder,
        };

        let (rgba, width, height) = icon_data()?;
        let menu = Menu::new();
        let show = MenuItem::new("显示 EasyAPI", true, None);
        let quit = MenuItem::new("退出 EasyAPI", true, None);
        menu.append_items(&[&show, &quit])
            .map_err(|e| e.to_string())?;
        let icon = TrayIconBuilder::new()
            .with_tooltip("EasyAPI")
            .with_icon(Icon::from_rgba(rgba, width, height).map_err(|e| e.to_string())?)
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .with_menu(Box::new(menu))
            .build()
            .map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::unbounded();
        let show_id = show.id().clone();
        let quit_id = quit.id().clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id == show_id {
                let _ = tx.unbounded_send(Action::Show);
            } else if event.id == quit_id {
                let _ = tx.unbounded_send(Action::Quit);
            }
        }));
        Ok((Self { _icon: icon }, rx))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
impl Tray {
    pub fn new() -> Result<(Self, mpsc::UnboundedReceiver<Action>), String> {
        Err("当前平台没有托盘支持".into())
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn icon_data() -> Result<(Vec<u8>, u32, u32), String> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(include_bytes!(
        "../../icons/32x32.png"
    )))
    .read_info()
    .map_err(|e| e.to_string())?;
    let mut rgba = vec![0; reader.output_buffer_size().ok_or("无效的图标大小")?];
    let frame = reader.next_frame(&mut rgba).map_err(|e| e.to_string())?;
    Ok((rgba, frame.width, frame.height))
}

pub fn window_icon() -> Option<window::Icon> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let (rgba, width, height) = icon_data().ok()?;
        window::icon::from_rgba(rgba, width, height).ok()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    None
}
