#import "../status_item.m"
#import <assert.h>

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        [NSApp finishLaunching];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 320, 200)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        [window makeKeyAndOrderFront:nil];
        NSData *png = [NSData dataWithContentsOfFile:@"docs/icon.png"];
        gewnabber_install_status(window.contentView, png.bytes, png.length);
        assert(statusItem.button.image != nil);
        assert([statusItem.menu.itemArray.lastObject action] == @selector(terminate:));
        assert([statusItem.menu.itemArray.lastObject target] == NSApp);
        gewnabber_hide();
        assert(NSApp.hidden);
        [statusItem.menu performActionForItemAtIndex:0];
        assert(!NSApp.hidden && window.visible);
        gewnabber_hide();
        // The directorbot listener requests activation from a background thread.
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{ gewnabber_restore(); });
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:5];
        while (NSApp.hidden && deadline.timeIntervalSinceNow > 0) {
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
        }
        assert(!NSApp.hidden && window.visible);
    }
}
