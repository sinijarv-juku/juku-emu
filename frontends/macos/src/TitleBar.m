#pragma once

#import <AppKit/AppKit.h>

#import "Disks.m"
#import "Renderer.m"
#import "Settings.m"
#import "Strings.m"

// The controls in the emulator window's title bar (spec §6.2): a button for
// each drive, which lights up while the drive works and opens its submenu of
// the Disks menu, and on the right the CRT profiles' menu and the Zoom
// setting's.
@interface TitleBar: NSObject<NSToolbarDelegate>

- (instancetype)initWithDisks:(DiskDrives *)disks;
// The menus the buttons open. The menu bar has the same ones.
- (void)setMenu:(NSMenu *)menu forDrive:(int)drive;
- (void)setProfileMenu:(NSMenu *)menu;
// Puts the controls in the window's title bar, which gets taller by them.
- (void)addToWindow:(NSWindow *)window;
// The drives at work, bit 0 for A:.
- (void)setBusyDrives:(uint8_t)drives;
// After a disk went in or out, or a setting changed.
- (void)update;

@end

// A drive's button: its letter and the front of a 5.25″ drive, with a slot
// and a light. The front is faint without a disk in the drive. A template
// image, which AppKit colors, but for the lit light.
static NSImage *driveImage(int drive, BOOL disk, BOOL busy)
{
    NSImage *image = [NSImage imageWithSize:NSMakeSize(31, 16) flipped:NO drawingHandler:^BOOL(NSRect rect) {
        NSColor *color = busy ? [NSColor labelColor] : [NSColor blackColor];
        NSDictionary *attributes = @{ NSFontAttributeName: [NSFont systemFontOfSize:13 weight:NSFontWeightMedium], NSForegroundColorAttributeName: color };
        NSString *letter = drive == 0 ? @"A" : @"B";
        NSSize size = [letter sizeWithAttributes:attributes];
        [letter drawAtPoint:NSMakePoint(4.5 - size.width / 2, 8 - size.height / 2) withAttributes:attributes];

        [[color colorWithAlphaComponent:disk ? 1.0 : 0.4] set];
        NSBezierPath *front = [NSBezierPath bezierPathWithRoundedRect:NSMakeRect(11.75, 2.75, 18.5, 10.5) xRadius:2 yRadius:2];
        [front setLineWidth:1.5];
        [front stroke];
        NSRectFillUsingOperation(NSMakeRect(14.5, 8.5, 13, 1.5), NSCompositingOperationSourceOver);

        if (busy) {
            [[NSColor systemRedColor] set];
        }

        NSRect light = busy ? NSMakeRect(14, 4, 3.5, 3.5) : NSMakeRect(14.5, 4.75, 2, 2);
        [[NSBezierPath bezierPathWithOvalInRect:light] fill];
        return YES;
    }];
    [image setTemplate:!busy];
    return image;
}

// A symbol with the small arrow of a button that opens a menu.
static NSImage *menuImage(NSString *name)
{
    NSImageSymbolConfiguration *size = [NSImageSymbolConfiguration configurationWithPointSize:15 weight:NSFontWeightRegular];
    NSImageSymbolConfiguration *small = [NSImageSymbolConfiguration configurationWithPointSize:8 weight:NSFontWeightBold];
    NSImage *symbol = [[NSImage imageWithSystemSymbolName:name accessibilityDescription:nil] imageWithSymbolConfiguration:size];
    NSImage *arrow = [[NSImage imageWithSystemSymbolName:@"chevron.down" accessibilityDescription:nil] imageWithSymbolConfiguration:small];
    NSSize first = [symbol size], second = [arrow size];
    NSSize whole = NSMakeSize(first.width + 5 + second.width, first.height);
    NSImage *image = [NSImage imageWithSize:whole flipped:NO drawingHandler:^BOOL(NSRect rect) {
        [symbol drawInRect:(NSRect){ NSZeroPoint, first }];
        [arrow drawInRect:(NSRect){ { first.width + 5, (first.height - second.height) / 2 }, second }];
        return YES;
    }];
    [image setTemplate:YES];
    return image;
}

// A button in the title bar that opens a menu while it is pressed. The menu
// may be one in the menu bar, which NSMenuToolbarItem's may not: that puts an
// item of its own first and shows the hidden ones.
@interface MenuButton: NSToolbarItem

@property(nonatomic) NSMenu *opens;
- (void)setTitle:(NSString *)title toolTip:(NSString *)toolTip;
- (void)setButtonImage:(NSImage *)image;

@end

@implementation MenuButton {
    NSButton *_button;
}

- (instancetype)initWithItemIdentifier:(NSToolbarItemIdentifier)identifier
{
    self = [super initWithItemIdentifier:identifier];

    if (self) {
        _button = [NSButton buttonWithTitle:@"" target:self action:@selector(open:)];
        [_button setBezelStyle:NSBezelStyleToolbar];
        [_button setImagePosition:NSImageOnly];
        // The keys stay the emulator's.
        [_button setRefusesFirstResponder:YES];
        [_button sendActionOn:NSEventMaskLeftMouseDown];
        [self setView:_button];
        [self setAutovalidates:NO];
        // In a window too narrow for it: its item in the overflow menu.
        NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:@"" action:@selector(openAtPointer:) keyEquivalent:@""];
        [item setTarget:self];
        [self setMenuFormRepresentation:item];
    }

    return self;
}

- (void)setTitle:(NSString *)title toolTip:(NSString *)toolTip
{
    [self setLabel:title];
    [[self menuFormRepresentation] setTitle:title];
    [_button setToolTip:toolTip];
    [_button setAccessibilityLabel:title];
}

- (void)setButtonImage:(NSImage *)image
{
    [_button setImage:image];
}

- (void)open:(NSButton *)sender
{
    [_button highlight:YES];
    NSPoint under = NSMakePoint(0, [_button isFlipped] ? NSMaxY([_button bounds]) + 6 : -6);
    [_opens popUpMenuPositioningItem:nil atLocation:under inView:_button];
    [_button highlight:NO];
    [self openClickedButton];
}

// A click on another button while the menu is open opens that one's: AppKit
// takes the click for closing the menu alone.
- (void)openClickedButton
{
    NSEvent *event = [NSApp currentEvent];
    BOOL click = [event type] == NSEventTypeLeftMouseDown || [event type] == NSEventTypeLeftMouseUp;

    if (!click || [event window] != [_button window]) {
        return;
    }

    for (NSToolbarItem *item in [[self toolbar] visibleItems]) {
        MenuButton *other = [item isKindOfClass:[MenuButton class]] && item != self && [item isEnabled] ? (MenuButton *)item : nil;

        if (other && NSPointInRect([other->_button convertPoint:[event locationInWindow] fromView:nil], [other->_button bounds])) {
            dispatch_async(dispatch_get_main_queue(), ^{
                [other open:other->_button];
            });
            return;
        }
    }
}

- (void)openAtPointer:(NSMenuItem *)sender
{
    [_opens popUpMenuPositioningItem:nil atLocation:[NSEvent mouseLocation] inView:nil];
}

- (BOOL)validateMenuItem:(NSMenuItem *)item
{
    return [self isEnabled];
}

@end

@implementation TitleBar {
    DiskDrives *_disks;
    MenuButton *_drives[JukuDriveCount];
    MenuButton *_profile;
    MenuButton *_zoom;
    uint8_t _busy;
}

static MenuButton *menuButton(NSString *identifier, NSString *title, NSString *symbol)
{
    MenuButton *button = [[MenuButton alloc] initWithItemIdentifier:identifier];
    [button setTitle:title toolTip:title];
    [button setButtonImage:menuImage(symbol)];
    return button;
}

- (instancetype)initWithDisks:(DiskDrives *)disks
{
    self = [super init];

    if (self) {
        _disks = disks;

        for (int drive = 0; drive < JukuDriveCount; drive++) {
            _drives[drive] = [[MenuButton alloc] initWithItemIdentifier:drive == 0 ? @"driveA" : @"driveB"];
        }

        _profile = menuButton(@"profile", localized(@"CRT Profile"), @"tv");
        _zoom = menuButton(@"zoom", localized(@"Zoom Level"), @"plus.magnifyingglass");
        NSMenu *levels = [[NSMenu alloc] initWithTitle:[_zoom label]];

        for (NSString *title in zoomTitles()) {
            [[levels addItemWithTitle:title action:@selector(selectZoom:) keyEquivalent:@""] setTag:[levels numberOfItems] - 1];
        }

        [_zoom setOpens:levels];
        __weak TitleBar *weakSelf = self;
        [disks setChanged:^{
            [weakSelf update];
        }];
        [self update];
    }

    return self;
}

- (void)setMenu:(NSMenu *)menu forDrive:(int)drive
{
    [_drives[drive] setOpens:menu];
}

- (void)setProfileMenu:(NSMenu *)menu
{
    [_profile setOpens:menu];
}

- (void)addToWindow:(NSWindow *)window
{
    NSToolbar *toolbar = [[NSToolbar alloc] initWithIdentifier:@"Juku"];
    [toolbar setDelegate:self];
    [toolbar setDisplayMode:NSToolbarDisplayModeIconOnly];
    [toolbar setAllowsUserCustomization:NO];
    [window setToolbarStyle:NSWindowToolbarStyleUnifiedCompact];
    [window setToolbar:toolbar];
}

- (void)setBusyDrives:(uint8_t)drives
{
    if (drives != _busy) {
        _busy = drives;
        [self updateImages];
    }
}

- (void)updateImages
{
    for (int drive = 0; drive < JukuDriveCount; drive++) {
        [_drives[drive] setButtonImage:driveImage(drive, [_disks hasDisk:drive], (_busy >> drive) & 1)];
    }
}

- (void)update
{
    for (int drive = 0; drive < JukuDriveCount; drive++) {
        NSString *title = [_disks menuTitleForDrive:drive];
        NSString *toolTip = [_disks hasDisk:drive] ? title : [NSString stringWithFormat:@"%@ %@", title, localized(@"No Disk")];
        [_drives[drive] setTitle:title toolTip:toolTip];
    }

    [self updateImages];
    // Both are of the CRT picture.
    [_profile setEnabled:settingBool(kSettingCRTEffects)];
    [_zoom setEnabled:settingBool(kSettingCRTEffects)];
}

- (NSArray<NSToolbarItemIdentifier> *)toolbarDefaultItemIdentifiers:(NSToolbar *)toolbar
{
    return @[
        [_drives[0] itemIdentifier], [_drives[1] itemIdentifier], NSToolbarFlexibleSpaceItemIdentifier,
        [_profile itemIdentifier], [_zoom itemIdentifier]
    ];
}

- (NSArray<NSToolbarItemIdentifier> *)toolbarAllowedItemIdentifiers:(NSToolbar *)toolbar
{
    return [self toolbarDefaultItemIdentifiers:toolbar];
}

- (NSToolbarItem *)toolbar:(NSToolbar *)toolbar itemForItemIdentifier:(NSToolbarItemIdentifier)identifier willBeInsertedIntoToolbar:(BOOL)flag
{
    for (NSToolbarItem *item in @[_drives[0], _drives[1], _profile, _zoom]) {
        if ([[item itemIdentifier] isEqualToString:identifier]) {
            return item;
        }
    }

    return nil;
}

@end
