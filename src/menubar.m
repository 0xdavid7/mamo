#import <AppKit/AppKit.h>
#include <math.h>

// ABI shared with menubar.rs. Negative values mean not available yet.
typedef struct { double cpu, ram, ssd; } MamoReadings;
typedef void (*MamoRead)(const void *, MamoReadings *);

static NSString *percentage(double value) {
    return isfinite(value) && value >= 0
        ? [NSString stringWithFormat:@"%.0f%%", fmin(value, 100.0)] : @"—";
}

@interface MamoMenuBar : NSObject <NSApplicationDelegate>
@property(nonatomic, strong) NSStatusItem *item;
@property(nonatomic, strong) NSTimer *timer;
@property(nonatomic, strong) NSMenuItem *cpu;
@property(nonatomic, strong) NSMenuItem *ram;
@property(nonatomic, strong) NSMenuItem *ssd;
@property(nonatomic, copy) NSString *dashboard;
@property(nonatomic) const void *context;
@property(nonatomic) MamoRead read;
@end

@implementation MamoMenuBar
- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    (void)notification;
    self.item = [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
    self.item.button.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
    self.item.button.toolTip = @"Mamo — CPU, RAM and system storage usage";
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Mamo"];
    menu.autoenablesItems = NO;
    self.cpu = [menu addItemWithTitle:@"CPU: —" action:NULL keyEquivalent:@""];
    self.ram = [menu addItemWithTitle:@"RAM: —" action:NULL keyEquivalent:@""];
    self.ssd = [menu addItemWithTitle:@"SSD: —" action:NULL keyEquivalent:@""];
    self.cpu.enabled = self.ram.enabled = self.ssd.enabled = NO;
    NSMenuItem *note = [menu addItemWithTitle:@"SSD = system volume space used, not health" action:NULL keyEquivalent:@""];
    note.enabled = NO;
    [menu addItem:[NSMenuItem separatorItem]];
    NSMenuItem *open = [menu addItemWithTitle:@"Open Mamo in Terminal" action:@selector(openDashboard:) keyEquivalent:@"o"];
    open.target = self;
    [menu addItem:[NSMenuItem separatorItem]];
    NSMenuItem *quit = [menu addItemWithTitle:@"Quit Mamo Menu Bar" action:@selector(quit:) keyEquivalent:@"q"];
    quit.target = self;
    self.item.menu = menu;
    [self refresh];
    // Keep the menu readings live while the dropdown is open as well.
    self.timer = [NSTimer timerWithTimeInterval:0.5 target:self selector:@selector(refresh) userInfo:nil repeats:YES];
    [[NSRunLoop mainRunLoop] addTimer:self.timer forMode:NSRunLoopCommonModes];
}
- (void)refresh {
    MamoReadings values = {-1, -1, -1};
    self.read(self.context, &values);
    NSString *cpu = percentage(values.cpu), *ram = percentage(values.ram), *ssd = percentage(values.ssd);
    self.item.button.title = [NSString stringWithFormat:@"CPU %@ · RAM %@ · SSD %@", cpu, ram, ssd];
    self.cpu.title = [@"CPU: " stringByAppendingString:cpu];
    self.ram.title = [@"RAM: " stringByAppendingString:ram];
    self.ssd.title = [@"SSD: " stringByAppendingString:ssd];
}
- (void)showLaunchError {
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = @"Could not open Mamo in Terminal";
    alert.informativeText = @"Run mamo in Terminal manually. If macOS denied automation, check System Settings → Privacy & Security → Automation.";
    [NSApp activateIgnoringOtherApps:YES];
    [alert runModal];
}
- (void)openDashboard:(id)sender {
    (void)sender;
    // Pass the shell command as argv, never interpolate it into AppleScript.
    NSTask *task = [[NSTask alloc] init];
    task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/osascript"];
    task.arguments = @[@"-e", @"on run argv\ntell application \"Terminal\"\nactivate\ndo script (item 1 of argv)\nend tell\nend run", @"--", self.dashboard];
    task.standardOutput = [NSFileHandle fileHandleForWritingAtPath:@"/dev/null"];
    task.standardError = [NSFileHandle fileHandleForWritingAtPath:@"/dev/null"];
    task.terminationHandler = ^(NSTask *finished) {
        if (finished.terminationStatus != 0) {
            dispatch_async(dispatch_get_main_queue(), ^{ [self showLaunchError]; });
        }
    };
    NSError *error = nil;
    if (![task launchAndReturnError:&error]) {
        task.terminationHandler = nil;
        [self showLaunchError];
    }
}
- (void)quit:(id)sender {
    (void)sender;
    [self.timer invalidate];
    self.timer = nil;
    [[NSStatusBar systemStatusBar] removeStatusItem:self.item];
    // Stop, rather than terminate/exit, so Rust joins its sampler on return.
    [NSApp stop:nil];
    NSEvent *event = [NSEvent otherEventWithType:NSEventTypeApplicationDefined
        location:NSZeroPoint modifierFlags:0 timestamp:0 windowNumber:0
        context:nil subtype:0 data1:0 data2:0];
    [NSApp postEvent:event atStart:YES];
}
@end

void mamo_menubar_run(const void *context, MamoRead read, const char *dashboard) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
        // NSApplication's delegate is not strongly retained. Keep this owner
        // alive through the entire event loop, even under ARC optimization.
        __attribute__((objc_precise_lifetime)) MamoMenuBar *delegate = [[MamoMenuBar alloc] init];
        delegate.context = context;
        delegate.read = read;
        delegate.dashboard = [NSString stringWithUTF8String:dashboard];
        app.delegate = delegate;
        [app run];
        app.delegate = nil;
    }
}
