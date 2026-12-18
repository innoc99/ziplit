#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <string.h>

static NSURL *fileURL(const char *path) {
    return [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
}

bool zl_trash(const char *path) {
    @autoreleasepool {
        return [[NSFileManager defaultManager] trashItemAtURL:fileURL(path) resultingItemURL:nil error:nil];
    }
}

@interface ZLDragSource : NSObject <NSDraggingSource>
@property(nonatomic, assign) void *context;
@property(nonatomic, assign) void (*finish)(void *);
@end
static ZLDragSource *activeDrag;

@implementation ZLDragSource
- (NSDragOperation)draggingSession:(NSDraggingSession *)session
    sourceOperationMaskForDraggingContext:(NSDraggingContext)context {
    return context == NSDraggingContextOutsideApplication ? NSDragOperationCopy : NSDragOperationNone;
}
- (void)draggingSession:(NSDraggingSession *)session endedAtPoint:(NSPoint)point
             operation:(NSDragOperation)operation {
    self.finish(self.context);
    activeDrag = nil;
}
@end

bool zl_drag(const char **paths, size_t count, void *context, void (*finish)(void *)) {
    if (![NSThread isMainThread] || activeDrag || !count || !(NSEvent.pressedMouseButtons & 1)) return false;
    NSWindow *window = NSApp.keyWindow;
    NSView *view = window.contentView;
    if (!view) return false;
    NSPoint location = window.mouseLocationOutsideOfEventStream;
    NSPoint point = [view convertPoint:location fromView:nil];
    NSEvent *event = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDragged location:location
        modifierFlags:NSEvent.modifierFlags timestamp:NSProcessInfo.processInfo.systemUptime
        windowNumber:window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:1];
    if (!event) return false;
    NSMutableArray *items = [NSMutableArray arrayWithCapacity:count];
    for (size_t i=0; i<count; i++) {
        NSURL *url = fileURL(paths[i]);
        NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:url];
        NSImage *icon = [NSWorkspace.sharedWorkspace iconForFile:url.path];
        [item setDraggingFrame:NSMakeRect(point.x-16,point.y-16,32,32) contents:icon];
        [items addObject:item];
    }
    activeDrag = [ZLDragSource new];
    activeDrag.context = context;
    activeDrag.finish = finish;
    NSDraggingSession *session = [view beginDraggingSessionWithItems:items event:event source:activeDrag];
    if (!session) activeDrag = nil;
    return session != nil;
}

int zl_language(void) {
    @autoreleasepool {
        NSArray *supported = @[@"en", @"ko", @"ja", @"zh-Hans", @"zh-Hant"];
        NSString *choice = [NSBundle preferredLocalizationsFromArray:supported
            forPreferences:NSLocale.preferredLanguages].firstObject;
        return choice ? (int)[supported indexOfObject:choice] : 0;
    }
}
