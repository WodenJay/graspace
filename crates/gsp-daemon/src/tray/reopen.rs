use objc2::{
    MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{NSApplication, NSApplicationDelegate};

define_class!(
    // SAFETY: NSObject has no subclassing requirements or extra state here.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct GraspaceReopenDelegate;

    // SAFETY: NSObject supplies the protocol implementation.
    unsafe impl NSObjectProtocol for GraspaceReopenDelegate {}

    // SAFETY: The selector and signature match NSApplicationDelegate.
    unsafe impl NSApplicationDelegate for GraspaceReopenDelegate {
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            // Launch Services can target the tray instead of the GUI. Let the
            // new GUI claim the window or raise its owner, even during shutdown.
            if let Err(error) = crate::upgrade::launch_gui() {
                eprintln!("Could not reopen Graspace: {error}");
            }
            false
        }
    }
);

pub(super) fn run(app: &NSApplication) {
    let allocated = GraspaceReopenDelegate::alloc(app.mtm()).set_ivars(());
    // SAFETY: This stateless subclass inherits NSObject's init.
    let delegate: Retained<GraspaceReopenDelegate> = unsafe { msg_send![super(allocated), init] };
    // NSApplication only holds a weak reference.
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
}
