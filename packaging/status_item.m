#import <AppKit/AppKit.h>

extern void gewnabber_disconnect(void);

static NSStatusItem *statusItem;
static __weak NSWindow *chatWindow;

static void presentWindow(void) {
    [NSApp unhide:nil];
    if (chatWindow.miniaturized) [chatWindow deminiaturize:nil];
    [NSApp activateIgnoringOtherApps:YES];
    [chatWindow makeKeyAndOrderFront:nil];
}

@interface GewnabberMenu : NSObject
- (void)openWindow:(id)sender;
@end
@implementation GewnabberMenu
- (void)openWindow:(id)sender { presentWindow(); }
@end

static GewnabberMenu *menuTarget;

// Called by eframe on the AppKit thread once its root NSView exists.
void gewnabber_install_status(NSView *view, const unsigned char *png, size_t length) {
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationWillTerminateNotification
        object:NSApp queue:nil usingBlock:^(NSNotification *note) { gewnabber_disconnect(); }];
    chatWindow = view.window;
    statusItem = [NSStatusBar.systemStatusBar statusItemWithLength:NSSquareStatusItemLength];
    NSImage *image = [[NSImage alloc] initWithData:[NSData dataWithBytes:png length:length]];
    image.size = NSMakeSize(18, 18);
    statusItem.button.image = image;
    statusItem.button.toolTip = @"Gewnabber";
    menuTarget = [GewnabberMenu new];
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Gewnabber"];
    NSMenuItem *open = [menu addItemWithTitle:@"Open Gewnabber" action:@selector(openWindow:) keyEquivalent:@""];
    open.target = menuTarget;
    [menu addItem:[NSMenuItem separatorItem]];
    NSMenuItem *quit = [menu addItemWithTitle:@"Quit Gewnabber" action:@selector(terminate:) keyEquivalent:@"q"];
    quit.target = NSApp;
    statusItem.menu = menu;
}

void gewnabber_hide(void) {
    [chatWindow orderOut:nil];
    [NSApp hide:nil];
}

// The network and single-instance listeners can call this while the app is hidden.
void gewnabber_restore(void) { dispatch_async(dispatch_get_main_queue(), ^{ presentWindow(); }); }
