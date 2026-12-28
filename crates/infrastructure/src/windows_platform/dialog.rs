pub fn show_error_message_box(title: &str, message: &str) {
    #[cfg(windows)]
    {
        use super::wide_null;
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

        let title = wide_null(title);
        let message = wide_null(message);
        // SAFETY: Both UTF-16 buffers are NUL-terminated and live for this synchronous call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        eprintln!("{message}");
    }
}
