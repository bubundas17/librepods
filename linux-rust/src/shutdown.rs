/// Ask the backend to stop active audio and unload the virtual microphone.
pub fn request() {
    // SAFETY: Sending SIGTERM to our own process triggers the backend's signal
    // listener, which performs bounded cleanup before exiting.
    unsafe { libc::kill(libc::getpid(), libc::SIGTERM); }
}
