#import <AppKit/AppKit.h>
#include <string.h>
#include <stdlib.h>

static NSProgressIndicator *bar;
static NSTextField *statusLine;
static NSString *okTitle, *cancelTitle;
static void (*cancelJob)(void);

@interface ZLProgress : NSObject <NSApplicationDelegate>
@end

@implementation ZLProgress
- (void)cancel:(NSButton *)sender {
    sender.enabled = NO;
    cancelJob();
}
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)app {
    cancelJob();
    return NSTerminateCancel;
}
@end

// 작업 스레드가 넘긴 문자열은 호출이 끝나기 전에 복사해요.
void zl_update(uint8_t percent, const char *info) {
    dispatch_sync(dispatch_get_main_queue(), ^{
        bar.indeterminate = NO;
        bar.doubleValue = percent;
        statusLine.stringValue = [NSString stringWithFormat:@"%u%%    ·    %@", (unsigned)percent, @(info)];
    });
}

char *zl_password(const char *title, const char *name) {
    __block char *result = NULL;
    dispatch_sync(dispatch_get_main_queue(), ^{
        NSAlert *alert = [NSAlert new];
        alert.messageText = @(title);
        alert.informativeText = @(name);
        NSSecureTextField *field = [[NSSecureTextField alloc] initWithFrame:NSMakeRect(0,0,290,24)];
        alert.accessoryView = field;
        [alert addButtonWithTitle:okTitle];
        [alert addButtonWithTitle:cancelTitle].keyEquivalent = @"\033";
        alert.window.initialFirstResponder = field;
        if ([alert runModal] == NSAlertFirstButtonReturn) {
            result = strdup(field.stringValue.UTF8String);
        }
    });
    return result;
}

void zl_free(char *value) { free(value); }

void zl_alert(const char *title, const char *detail) {
    dispatch_sync(dispatch_get_main_queue(), ^{
        NSAlert *alert = [NSAlert new];
        alert.messageText = @(title);
        alert.informativeText = @(detail);
        [alert addButtonWithTitle:okTitle];
        [alert runModal];
    });
}

void zl_show(const char *title, const char *name, const char *cancel, const char *ok,
             void *context, void (*work)(void *), void (*stop)(void)) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        __attribute__((objc_precise_lifetime)) ZLProgress *delegate = [ZLProgress new];
        NSApp.delegate = delegate;
        cancelJob = stop;
        okTitle = @(ok);
        cancelTitle = @(cancel);
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,420,130)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        window.title = @(title);
        window.releasedWhenClosed = NO;
        NSTextField *file = [NSTextField labelWithString:@(name)];
        file.frame = NSMakeRect(20,90,380,20);
        file.lineBreakMode = NSLineBreakByTruncatingMiddle;
        file.maximumNumberOfLines = 1;
        file.font = [NSFont boldSystemFontOfSize:13];
        bar = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(20,61,380,18)];
        bar.style = NSProgressIndicatorStyleBar;
        bar.maxValue = 100;
        bar.indeterminate = YES;
        [bar startAnimation:nil];
        statusLine = [NSTextField labelWithString:@""];
        statusLine.frame = NSMakeRect(20,21,264,20);
        statusLine.textColor = NSColor.secondaryLabelColor;
        NSButton *button = [NSButton buttonWithTitle:cancelTitle target:delegate action:@selector(cancel:)];
        button.frame = NSMakeRect(290,12,116,32);
        button.keyEquivalent = @"\033";
        for (NSView *view in @[file,bar,statusLine,button]) [window.contentView addSubview:view];
        [window center];
        [window makeKeyAndOrderFront:nil];
        [NSApp activateIgnoringOtherApps:YES];
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
            @autoreleasepool { work(context); }
            dispatch_async(dispatch_get_main_queue(), ^{
                [window orderOut:nil];
                [NSApp stop:nil];
                [NSApp postEvent:[NSEvent otherEventWithType:NSEventTypeApplicationDefined
                    location:NSZeroPoint modifierFlags:0 timestamp:0 windowNumber:0
                    context:nil subtype:0 data1:0 data2:0] atStart:YES];
            });
        });
        [NSApp run];
        NSApp.delegate = nil;
    }
}
