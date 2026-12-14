#pragma once

#import <AppKit/AppKit.h>

#import "Roms.m"
#import "Profiles.m"
#import "Settings.m"
#import "../../shared/CRTShared.h"
#import "Strings.m"

// The Settings window (spec §6.7): General (mouse, language), Display (the
// CRT), Sound (the key click and the drive sounds) and Machine (the ROMs, the
// T3.2 clock and the debugger), as panes chosen from a toolbar, each a simple
// form built in code.
// Changes apply immediately; the menu and this window stay in sync through
// NSUserDefaults notifications.
@interface SettingsWindow: NSObject<NSWindowDelegate, NSToolbarDelegate>

- (void)show;
// False grays out Key Click: the ROM in the machine has no click code the
// patch can change (spec §4.3).
- (void)setKeyClickAvailable:(BOOL)available;

@end

@implementation SettingsWindow {
    NSWindow *_window;
    NSArray<NSView *> *_panes;
    NSInteger _pane;
    NSButton *_crtEffects;
    NSPopUpButton *_zoom;
    NSTextField *_zoomLabel;
    NSPopUpButton *_material;
    NSTextField *_materialLabel;
    NSPopUpButton *_environment;
    NSButton *_restoreZoom;
    NSButton *_glassReflections;
    NSButton *_testPattern;
    NSTextField *_environmentLabel;
    NSButton *_keyClick;
    NSButton *_driveSounds;
    NSButton *_driveIdleMute;
    NSTextField *_driveVolumeLabel;
    NSTextField *_driveSpreadLabel;
    NSTextField *_driveSpreadNote;
    NSButton *_printerSounds;
    NSTextField *_printerVolumeLabel;
    NSTextField *_printerWidthLabel;
    NSTextField *_printerWidthNote;
    NSButton *_ramDisk;
    NSButton *_t32FastClock;
    NSButton *_debugger;
    NSTextField *_debuggerNote;
    NSGridRow *_keyClickNoteRow;
    BOOL _keyClickAvailable;
    NSDictionary<NSString *, NSSlider *> *_sliders;
    NSPopUpButton *_systemRom;
    NSPopUpButton *_expansionRom;
    NSPopUpButton *_language;
    NSPopUpButton *_profile;
    NSTextField *_profileLabel;
    NSButton *_saveProfile;
    NSButton *_saveProfileAs;
    NSButton *_showProfiles;
}

// The panes in toolbar order: the toolbar item's identifier, which is also
// its label's key, and its SF Symbol.
enum { kPaneGeneral, kPaneDisplay, kPaneSound, kPaneMachine, kPaneCount };

static NSString *const kPaneNames[kPaneCount] = {@"General", @"Display", @"Sound", @"Machine"};
static NSString *const kPaneSymbols[kPaneCount] = {@"gearshape", @"display", @"speaker.wave.2", @"cpu"};

// Language codes in the Language pop-up; NSNull is "System Default". The
// languages are named in their own language, as macOS does.
static NSArray *languageCodes(void)
{
    return @[[NSNull null], @"en", @"et"];
}

// The sliders' widths: the profile buttons' width, and that of the Display
// pane's sliders, which stand in pairs.
static const CGFloat kSliderWidth = 265.0;
static const CGFloat kPairedSliderWidth = 130.0;

// A line parting a form's sections.
static NSBox *formSeparator(void)
{
    NSBox *line = [[NSBox alloc] initWithFrame:NSZeroRect];
    [line setBoxType:NSBoxSeparator];
    return line;
}

static NSTextField *formLabel(NSString *key)
{
    NSTextField *label = [NSTextField labelWithString:localized(key)];
    [label setAlignment:NSTextAlignmentRight];
    return label;
}

static NSTextField *formNote(NSString *key)
{
    NSTextField *note = [NSTextField labelWithString:localized(key)];
    [note setFont:[NSFont systemFontOfSize:[NSFont smallSystemFontSize]]];
    [note setTextColor:[NSColor secondaryLabelColor]];
    return note;
}

// A note that wraps at `width`: one longer than its column's controls are
// wide, which would otherwise widen the column and the window to its length.
static NSTextField *formWrappingNote(NSString *key, CGFloat width)
{
    NSTextField *note = [NSTextField wrappingLabelWithString:localized(key)];
    [note setSelectable:NO];
    [note setFont:[NSFont systemFontOfSize:[NSFont smallSystemFontSize]]];
    [note setTextColor:[NSColor secondaryLabelColor]];
    [note setPreferredMaxLayoutWidth:width];
    return note;
}

static NSGridView *formGrid(NSArray<NSArray<NSView *> *> *rows)
{
    NSGridView *grid = [NSGridView gridViewWithViews:rows];
    [grid setRowSpacing:10.0];
    [grid setColumnSpacing:8.0];
    [grid setTranslatesAutoresizingMaskIntoConstraints:NO];
    [[grid columnAtIndex:0] setXPlacement:NSGridCellPlacementTrailing];
    [grid setRowAlignment:NSGridRowAlignmentFirstBaseline];
    return grid;
}

// A row that starts a group of its own (12) or holds the note under the row
// above it (-4).
static void padRows(NSGridView *grid, NSArray<NSNumber *> *groups, NSArray<NSNumber *> *notes)
{
    for (NSNumber *row in groups) {
        [[grid rowAtIndex:[row integerValue]] setTopPadding:12.0];
    }

    for (NSNumber *row in notes) {
        [[grid rowAtIndex:[row integerValue]] setTopPadding:-4.0];
    }
}

// The form with the window's margins around it; its fitting size is the
// window's content size while the pane is shown.
static NSView *paneView(NSGridView *grid)
{
    NSView *pane = [[NSView alloc] initWithFrame:NSZeroRect];
    [pane addSubview:grid];
    [NSLayoutConstraint activateConstraints:@[
        [[grid leadingAnchor] constraintEqualToAnchor:[pane leadingAnchor] constant:20.0],
        [[grid trailingAnchor] constraintEqualToAnchor:[pane trailingAnchor] constant:-20.0],
        [[grid topAnchor] constraintEqualToAnchor:[pane topAnchor] constant:20.0],
        [[grid bottomAnchor] constraintEqualToAnchor:[pane bottomAnchor] constant:-20.0],
    ]];
    return pane;
}

- (NSSlider *)sliderFor:(NSString *)key min:(double)min max:(double)max width:(CGFloat)width
{
    NSSlider *slider = [NSSlider sliderWithValue:settingDouble(key) minValue:min maxValue:max target:self action:@selector(sliderChanged:)];
    [slider setIdentifier:key];
    [slider setContinuous:YES];
    [[slider widthAnchor] constraintEqualToConstant:width].active = YES;
    return slider;
}

// A slider as wide as the Display pane's profile buttons, so the column is
// even.
- (NSSlider *)sliderFor:(NSString *)key min:(double)min max:(double)max
{
    return [self sliderFor:key min:min max:max width:kSliderWidth];
}

// One of the Display pane's sliders, which stand in pairs (displayPane).
- (NSSlider *)pairedSliderFor:(NSString *)key min:(double)min max:(double)max
{
    return [self sliderFor:key min:min max:max width:kPairedSliderWidth];
}

- (NSView *)generalPane
{
    _language = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_language addItemsWithTitles:@[localized(@"System Default"), @"English", @"Eesti"]];
    [_language setTarget:self];
    [_language setAction:@selector(languageChanged:)];

    NSGridView *grid = formGrid(@[
        @[formLabel(@"Mouse Speed:"), _sliders[kSettingMouseSensitivity]],
        @[formLabel(@"Language:"), _language],
        @[[NSGridCell emptyContentView], formNote(@"Takes effect the next time Juku opens.")],
    ]);
    padRows(grid, @[@1], @[@2]);
    return paneView(grid);
}

- (NSView *)soundPane
{
    _keyClick = [NSButton checkboxWithTitle:localized(@"Key Click") target:self action:@selector(keyClickChanged:)];
    _driveSounds = [NSButton checkboxWithTitle:localized(@"Drive Sounds") target:self action:@selector(driveSoundsChanged:)];
    _driveIdleMute = [NSButton checkboxWithTitle:localized(@"Fade Out the Motor When Idle for 10 s") target:self action:@selector(driveIdleMuteChanged:)];
    _driveVolumeLabel = formLabel(@"Drive Volume:");
    _driveSpreadLabel = formLabel(@"Drive Separation:");
    _printerSounds = [NSButton checkboxWithTitle:localized(@"Printer Sounds") target:self action:@selector(printerSoundsChanged:)];
    _printerVolumeLabel = formLabel(@"Printer Volume:");
    _printerWidthLabel = formLabel(@"Printer Width:");
    // As wide as the widest control in the column, Fade Out's checkbox, but
    // no narrower than 290, at which the English note takes three lines.
    CGFloat noteWidth = fmax([_driveIdleMute fittingSize].width, 290.0);
    _driveSpreadNote = formWrappingNote(@"The two drives sat side by side in the disk unit under the monitor, A: on the left. The default places them as heard from in front of the monitor.", noteWidth);
    _printerWidthNote = formWrappingNote(@"The sounds follow the print head along the line, left to right. The default is as wide as the line sounds from in front of the printer.", noteWidth);

    NSGridView *grid = formGrid(@[
        @[formLabel(@"Keyboard:"), _keyClick],
        @[[NSGridCell emptyContentView], formNote(@"This ROM's key click cannot be changed.")],
        @[formLabel(@"Disk Drives:"), _driveSounds],
        @[_driveVolumeLabel, _sliders[kSettingDriveSoundsVolume]],
        @[_driveSpreadLabel, _sliders[kSettingDriveSoundsSpread]],
        @[[NSGridCell emptyContentView], _driveSpreadNote],
        @[[NSGridCell emptyContentView], _driveIdleMute],
        @[formLabel(@"Printer:"), _printerSounds],
        @[_printerVolumeLabel, _sliders[kSettingPrinterSoundsVolume]],
        @[_printerWidthLabel, _sliders[kSettingPrinterSoundsWidth]],
        @[[NSGridCell emptyContentView], _printerWidthNote],
    ]);
    padRows(grid, @[@2, @7], @[@1, @5, @10]);
    // The note goes with the slider above it, not with the checkbox below.
    [[grid rowAtIndex:6] setTopPadding:4.0];
    _keyClickNoteRow = [grid rowAtIndex:1];
    return paneView(grid);
}

- (NSView *)displayPane
{
    _crtEffects = [NSButton checkboxWithTitle:localized(@"CRT Effects") target:self action:@selector(crtEffectsChanged:)];
    // Zoom: its items in the order of the setting's values (core/src/crt.rs, ZOOM_MARGINS).
    _zoom = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_zoom addItemsWithTitles:@[localized(@"Tube Only"), localized(@"Screen"), localized(@"Screen and Bezel"),
                                localized(@"Screen and Badge"), localized(@"Whole Monitor")]];
    [_zoom setTarget:self];
    [_zoom setAction:@selector(zoomChanged:)];
    _zoomLabel = formLabel(@"Zoom:");
    // Material: the monitor's plastics (CRTShared.h), each item tagged
    // with its setting's value.
    _material = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_material addItemsWithTitles:@[localized(@"Satin Black"), localized(@"Glossy Brown"), localized(@"Matte Light Gray")]];
    [[_material itemAtIndex:0] setTag:kMaterialSatin];
    [[_material itemAtIndex:1] setTag:kMaterialGlossy];
    [[_material itemAtIndex:2] setTag:kMaterialMatte];
    [_material setTarget:self];
    [_material setAction:@selector(materialChanged:)];
    _materialLabel = formLabel(@"Material:");
    // Room: the homes first, each item tagged with its setting's value
    // (CRTShared.h), which stays as it was when the menu's order changes.
    _environment = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_environment addItemsWithTitles:@[localized(@"At Home"), localized(@"At Home at Night"), localized(@"At School")]];
    [[_environment itemAtIndex:0] setTag:kRoomHome];
    [[_environment itemAtIndex:1] setTag:kRoomNight];
    [[_environment itemAtIndex:2] setTag:kRoomSchool];
    [_environment setTarget:self];
    [_environment setAction:@selector(environmentChanged:)];
    _environmentLabel = formLabel(@"Room:");
    _restoreZoom = [NSButton checkboxWithTitle:localized(@"Restore Zoom with Profile") target:self action:@selector(restoreZoomChanged:)];
    _glassReflections = [NSButton checkboxWithTitle:localized(@"Reflections on the Glass") target:self action:@selector(glassReflectionsChanged:)];
    _testPattern = [NSButton checkboxWithTitle:localized(@"Show Test Pattern") target:self action:@selector(testPatternChanged:)];
    // The CRT profile (Profiles.m): the pop-up chooses one, its items made
    // afresh in updateProfiles; the buttons save and show them.
    _profile = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_profile setTarget:self];
    [_profile setAction:@selector(profileChanged:)];
    _profileLabel = formLabel(@"Profile:");
    _saveProfile = [NSButton buttonWithTitle:localized(@"Save") target:self action:@selector(saveProfile:)];
    _saveProfileAs = [NSButton buttonWithTitle:localized(@"Save As…") target:self action:@selector(saveProfileAs:)];
    _showProfiles = [NSButton buttonWithTitle:localized(@"Show in Finder") target:self action:@selector(showProfiles:)];
    NSStackView *profileButtons = [NSStackView stackViewWithViews:@[_saveProfile, _saveProfileAs, _showProfiles]];
    [profileButtons setSpacing:8.0];

    // The profile; the monitor's controls, its knobs and its geometry; the
    // CRT's emulation, the tube's look; and the monitor and the room round
    // it: all a profile holds but CRT Effects. Lines part the sections. The sliders stand in pairs, horizontal and
    // vertical side by side, as on a monitor's panel, in two columns of a
    // label and a slider, all as wide; the other rows' controls span both.
    NSView *none = [NSGridCell emptyContentView];
    NSArray<NSArray<NSView *> *> *rows = @[
        @[none, _crtEffects, none, none],
        @[_profileLabel, _profile, none, none],
        @[none, profileButtons, none, none],
        @[formSeparator(), none, none, none],
        @[formLabel(@"Brightness:"), _sliders[kSettingBrightness], formLabel(@"Contrast:"), _sliders[kSettingContrast]],
        @[formLabel(@"H-Position:"), _sliders[kSettingHPosition], formLabel(@"V-Position:"), _sliders[kSettingVPosition]],
        @[formLabel(@"H-Size:"), _sliders[kSettingHSize], formLabel(@"V-Size:"), _sliders[kSettingVSize]],
        @[formLabel(@"H-Linearity:"), _sliders[kSettingHLinearity], formLabel(@"V-Linearity:"), _sliders[kSettingVLinearity]],
        @[formLabel(@"Pincushion:"), _sliders[kSettingPincushion], none, none],
        @[none, _testPattern, none, none],
        @[formSeparator(), none, none, none],
        @[formLabel(@"Scanlines:"), _sliders[kSettingScanlines], formLabel(@"Glow:"), _sliders[kSettingGlow]],
        @[formSeparator(), none, none, none],
        @[_zoomLabel, _zoom, none, none],
        @[none, _restoreZoom, none, none],
        @[_materialLabel, _material, none, none],
        @[_environmentLabel, _environment, none, none],
        @[formLabel(@"Room Light:"), _sliders[kSettingRoom], none, none],
        @[none, _glassReflections, none, none],
    ];
    NSGridView *grid = formGrid(rows);
    [[grid columnAtIndex:2] setXPlacement:NSGridCellPlacementTrailing];
    // Space between the pairs' columns, beyond the grid's own.
    [[grid columnAtIndex:2] setLeadingPadding:12.0];

    for (NSInteger row = 0; row < (NSInteger)[rows count]; row++) {
        NSArray<NSView *> *views = rows[row];

        if ([views[0] isKindOfClass:[NSBox class]]) {
            // A line across the form, with the same room above and below.
            [grid mergeCellsInHorizontalRange:NSMakeRange(0, 4) verticalRange:NSMakeRange(row, 1)];
            [[grid rowAtIndex:row] setRowAlignment:NSGridRowAlignmentNone];
            [[grid rowAtIndex:row] setYPlacement:NSGridCellPlacementCenter];
            [[grid cellForView:views[0]] setXPlacement:NSGridCellPlacementFill];
            [[grid rowAtIndex:row] setTopPadding:2.0];
            [[grid rowAtIndex:row + 1] setTopPadding:2.0];
        } else if (views[2] == none && ![views[1] isKindOfClass:[NSSlider class]]) {
            [grid mergeCellsInHorizontalRange:NSMakeRange(1, 3) verticalRange:NSMakeRange(row, 1)];
        }
    }

    padRows(grid, @[@1], @[]);
    return paneView(grid);
}

- (NSView *)machinePane
{
    _systemRom = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_systemRom setTarget:self];
    [_systemRom setAction:@selector(systemRomChanged:)];

    _expansionRom = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_expansionRom setTarget:self];
    [_expansionRom setAction:@selector(expansionRomChanged:)];

    _ramDisk = [NSButton checkboxWithTitle:localized(@"192 KB Extra RAM") target:self action:@selector(ramDiskChanged:)];
    _t32FastClock = [NSButton checkboxWithTitle:localized(@"Clock at 1.23 MHz") target:self action:@selector(t32FastClockChanged:)];
    _debugger = [NSButton checkboxWithTitle:localized(@"Accept Connections") target:self action:@selector(debuggerChanged:)];
    _debuggerNote = formNote(@"");

    NSGridView *grid = formGrid(@[
        @[formLabel(@"System ROM:"), _systemRom],
        @[[NSGridCell emptyContentView], formNote(@"Changing the ROM restarts the machine.")],
        @[formLabel(@"Expansion ROM:"), _expansionRom],
        @[[NSGridCell emptyContentView], formNote(@"Start it with A at the * prompt. Changing it restarts the machine.")],
        @[formLabel(@"RAM Disk:"), _ramDisk],
        @[[NSGridCell emptyContentView], formNote(@"EKDOS 2.29 and 2.30 use it as drive C:. Changing it restarts the machine.")],
        @[formLabel(@"Timer T3.2:"), _t32FastClock],
        @[[NSGridCell emptyContentView], formNote(@"RDEM needs it, but the RomBios stopwatch then runs too fast.")],
        @[formLabel(@"Debugger:"), _debugger],
        @[[NSGridCell emptyContentView], _debuggerNote],
    ]);
    padRows(grid, @[@2, @4, @6, @8], @[@1, @3, @5, @7, @9]);
    return paneView(grid);
}

- (void)build
{
    _sliders = @{
        kSettingBrightness: [self pairedSliderFor:kSettingBrightness min:0.0 max:1.0],
        kSettingContrast: [self pairedSliderFor:kSettingContrast min:0.25 max:1.3],
        kSettingHPosition: [self pairedSliderFor:kSettingHPosition min:0.0 max:2.0],
        kSettingVPosition: [self pairedSliderFor:kSettingVPosition min:0.0 max:2.0],
        kSettingHSize: [self pairedSliderFor:kSettingHSize min:0.0 max:2.0],
        kSettingVSize: [self pairedSliderFor:kSettingVSize min:0.0 max:2.0],
        kSettingHLinearity: [self pairedSliderFor:kSettingHLinearity min:0.0 max:2.0],
        kSettingVLinearity: [self pairedSliderFor:kSettingVLinearity min:0.0 max:2.0],
        kSettingPincushion: [self pairedSliderFor:kSettingPincushion min:0.0 max:2.0],
        kSettingScanlines: [self pairedSliderFor:kSettingScanlines min:0.0 max:1.0],
        kSettingGlow: [self pairedSliderFor:kSettingGlow min:0.0 max:0.4],
        kSettingRoom: [self pairedSliderFor:kSettingRoom min:0.0 max:1.0],
        kSettingMouseSensitivity: [self sliderFor:kSettingMouseSensitivity min:0.1 max:2.0],
        kSettingDriveSoundsVolume: [self sliderFor:kSettingDriveSoundsVolume min:0.0 max:2.0],
        kSettingDriveSoundsSpread: [self sliderFor:kSettingDriveSoundsSpread min:0.0 max:1.0],
        kSettingPrinterSoundsVolume: [self sliderFor:kSettingPrinterSoundsVolume min:0.0 max:2.0],
        kSettingPrinterSoundsWidth: [self sliderFor:kSettingPrinterSoundsWidth min:0.0 max:1.0],
    };

    _panes = @[[self generalPane], [self displayPane], [self soundPane], [self machinePane]];

    _window = [[NSWindow alloc] initWithContentRect:NSZeroRect
                                          styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
                                            backing:NSBackingStoreBuffered
                                              defer:YES];
    [_window setReleasedWhenClosed:NO];
    [_window setDelegate:self];

    NSToolbar *toolbar = [[NSToolbar alloc] initWithIdentifier:@"Settings"];
    [toolbar setDelegate:self];
    [_window setToolbar:toolbar];
    [_window setToolbarStyle:NSWindowToolbarStylePreference];

    [[NSNotificationCenter defaultCenter] addObserver:self
                                             selector:@selector(defaultsChanged:)
                                                 name:NSUserDefaultsDidChangeNotification
                                               object:nil];
}

- (NSArray<NSToolbarItemIdentifier> *)paneIdentifiers
{
    return [NSArray arrayWithObjects:kPaneNames count:kPaneCount];
}

- (NSArray<NSToolbarItemIdentifier> *)toolbarAllowedItemIdentifiers:(NSToolbar *)toolbar
{
    return [self paneIdentifiers];
}

- (NSArray<NSToolbarItemIdentifier> *)toolbarDefaultItemIdentifiers:(NSToolbar *)toolbar
{
    return [self paneIdentifiers];
}

- (NSArray<NSToolbarItemIdentifier> *)toolbarSelectableItemIdentifiers:(NSToolbar *)toolbar
{
    return [self paneIdentifiers];
}

- (NSToolbarItem *)toolbar:(NSToolbar *)toolbar itemForItemIdentifier:(NSToolbarItemIdentifier)identifier willBeInsertedIntoToolbar:(BOOL)flag
{
    NSInteger pane = [[self paneIdentifiers] indexOfObject:identifier];
    NSToolbarItem *item = [[NSToolbarItem alloc] initWithItemIdentifier:identifier];
    [item setLabel:localized(identifier)];
    [item setImage:[NSImage imageWithSystemSymbolName:kPaneSymbols[pane] accessibilityDescription:nil]];
    [item setTag:pane];
    [item setTarget:self];
    [item setAction:@selector(paneChosen:)];
    return item;
}

- (void)paneChosen:(NSToolbarItem *)sender
{
    [self showPane:[sender tag] animate:YES];
}

// Shows the pane with its name as the window's title, as System Settings
// does, and fits the window to it, keeping the title bar in place. The new
// pane goes in once the window has its size, so its constraints never
// fight the animation.
- (void)showPane:(NSInteger)pane animate:(BOOL)animate
{
    _pane = pane;
    [[_window toolbar] setSelectedItemIdentifier:kPaneNames[pane]];
    [_window setTitle:localized(kPaneNames[pane])];
    [_window setContentView:[[NSView alloc] initWithFrame:NSZeroRect]];
    [self fitWindowTo:_panes[pane] animate:animate];
    [_window setContentView:_panes[pane]];
}

- (void)fitWindowTo:(NSView *)pane animate:(BOOL)animate
{
    NSRect frame = [_window frame];
    NSRect content = [_window contentRectForFrameRect:frame];
    content.size = [pane fittingSize];
    NSRect newFrame = [_window frameRectForContentRect:content];
    newFrame.origin.y = NSMaxY(frame) - newFrame.size.height;
    [_window setFrame:newFrame display:YES animate:animate && [_window isVisible]];
}

- (instancetype)init
{
    self = [super init];
    _keyClickAvailable = YES;
    return self;
}

- (void)setKeyClickAvailable:(BOOL)available
{
    _keyClickAvailable = available;
    [_keyClick setEnabled:available];

    if (!_keyClickNoteRow || [_keyClickNoteRow isHidden] == available) {
        return;
    }

    // Another pane fits the window when it is shown. Later, because this
    // may be called from a defaults change posted while a fitting size is
    // being measured, and measuring again inside it aborts in the text
    // layout.
    [_keyClickNoteRow setHidden:available];
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_pane == kPaneSound && [self->_window contentView] == self->_panes[kPaneSound]) {
            [self fitWindowTo:self->_panes[kPaneSound] animate:NO];
        }
    });
}

- (void)show
{
    if (!_window) {
        [self build];
        [self setKeyClickAvailable:_keyClickAvailable];
        [self defaultsChanged:nil];
        [self showPane:_pane animate:NO];
        [_window center];
    }

    [_window makeKeyAndOrderFront:nil];
}

- (void)defaultsChanged:(NSNotification *)notification
{
    [_crtEffects setState:settingBool(kSettingCRTEffects) ? NSControlStateValueOn : NSControlStateValueOff];
    // Zoom frames the CRT picture: with CRT Effects off there is nothing
    // round the tube to show.
    BOOL crt = settingBool(kSettingCRTEffects);
    [_zoom selectItemAtIndex:MIN(MAX(settingInteger(kSettingZoom), 0), [_zoom numberOfItems] - 1)];
    [_zoom setEnabled:crt];
    [_zoomLabel setTextColor:crt ? [NSColor labelColor] : [NSColor disabledControlTextColor]];
    [_material selectItemWithTag:MIN(MAX(settingInteger(kSettingMaterial), 0), kMaterialCount - 1)];
    [_material setEnabled:crt];
    [_materialLabel setTextColor:crt ? [NSColor labelColor] : [NSColor disabledControlTextColor]];
    [_environment selectItemWithTag:MIN(MAX(settingInteger(kSettingEnvironment), 0), kRoomCount - 1)];
    [_environment setEnabled:crt];
    [_environmentLabel setTextColor:crt ? [NSColor labelColor] : [NSColor disabledControlTextColor]];
    [_restoreZoom setState:settingBool(kSettingRestoreZoom) ? NSControlStateValueOn : NSControlStateValueOff];
    [_restoreZoom setEnabled:crt];
    [_glassReflections setState:settingBool(kSettingGlassReflections) ? NSControlStateValueOn : NSControlStateValueOff];
    [_glassReflections setEnabled:crt];
    [_testPattern setState:testPatternShown() ? NSControlStateValueOn : NSControlStateValueOff];
    [_keyClick setState:settingBool(kSettingKeyClick) ? NSControlStateValueOn : NSControlStateValueOff];
    [_driveSounds setState:settingBool(kSettingDriveSounds) ? NSControlStateValueOn : NSControlStateValueOff];
    [_driveIdleMute setState:settingBool(kSettingDriveIdleMute) ? NSControlStateValueOn : NSControlStateValueOff];
    [_ramDisk setState:settingBool(kSettingRamDisk) ? NSControlStateValueOn : NSControlStateValueOff];
    [_t32FastClock setState:settingBool(kSettingT32FastClock) ? NSControlStateValueOn : NSControlStateValueOff];
    [_debugger setState:settingBool(kSettingDebugger) ? NSControlStateValueOn : NSControlStateValueOff];
    [_debuggerNote setStringValue:[NSString stringWithFormat:localized(@"VS Code and other DAP clients connect on port %ld, from this Mac only."),
                                                             (long)settingInteger(kSettingDebuggerPort)]];
    // The drive sounds' settings apply only while they are on, and the
    // sliders' labels are grayed with them.
    BOOL driveSounds = settingBool(kSettingDriveSounds);
    [_sliders[kSettingDriveSoundsVolume] setEnabled:driveSounds];
    [_sliders[kSettingDriveSoundsSpread] setEnabled:driveSounds];
    [_driveVolumeLabel setTextColor:driveSounds ? [NSColor labelColor] : [NSColor disabledControlTextColor]];
    [_driveSpreadLabel setTextColor:driveSounds ? [NSColor labelColor] : [NSColor disabledControlTextColor]];
    [_driveSpreadNote setTextColor:driveSounds ? [NSColor secondaryLabelColor] : [NSColor disabledControlTextColor]];
    [_driveIdleMute setEnabled:driveSounds];
    BOOL printerSounds = settingBool(kSettingPrinterSounds);
    [_printerSounds setState:printerSounds ? NSControlStateValueOn : NSControlStateValueOff];
    [_sliders[kSettingPrinterSoundsVolume] setEnabled:printerSounds];
    [_sliders[kSettingPrinterSoundsWidth] setEnabled:printerSounds];
    [_printerVolumeLabel setTextColor:printerSounds ? [NSColor labelColor] : [NSColor disabledControlTextColor]];
    [_printerWidthLabel setTextColor:printerSounds ? [NSColor labelColor] : [NSColor disabledControlTextColor]];
    [_printerWidthNote setTextColor:printerSounds ? [NSColor secondaryLabelColor] : [NSColor disabledControlTextColor]];

    for (NSString *key in _sliders) {
        [_sliders[key] setDoubleValue:settingDouble(key)];
    }

    [self updateProfiles];

    [self updateSystemRom];
    [self updateExpansionRom];

    // System Settings may store a region too, as in "et-EE".
    NSString *language = settingLanguage();
    NSInteger index = 0;

    for (NSInteger i = 1; language && i < (NSInteger)[languageCodes() count]; i++) {
        NSString *code = languageCodes()[i];

        if ([language isEqualToString:code] || [language hasPrefix:[code stringByAppendingString:@"-"]]) {
            index = i;
        }
    }

    [_language selectItemAtIndex:index];
}

- (void)crtEffectsChanged:(NSButton *)sender
{
    setSetting(kSettingCRTEffects, @([sender state] == NSControlStateValueOn));
}

- (void)zoomChanged:(NSPopUpButton *)sender
{
    setSetting(kSettingZoom, @([sender indexOfSelectedItem]));
}

- (void)restoreZoomChanged:(NSButton *)sender
{
    setSetting(kSettingRestoreZoom, @([sender state] == NSControlStateValueOn));
}

- (void)testPatternChanged:(NSButton *)sender
{
    setTestPatternShown([sender state] == NSControlStateValueOn);
}

- (void)glassReflectionsChanged:(NSButton *)sender
{
    setSetting(kSettingGlassReflections, @([sender state] == NSControlStateValueOn));
}

- (void)materialChanged:(NSPopUpButton *)sender
{
    setSetting(kSettingMaterial, @([sender selectedTag]));
}

- (void)environmentChanged:(NSPopUpButton *)sender
{
    setSetting(kSettingEnvironment, @([sender selectedTag]));
}

- (void)keyClickChanged:(NSButton *)sender
{
    setSetting(kSettingKeyClick, @([sender state] == NSControlStateValueOn));
}

- (void)driveSoundsChanged:(NSButton *)sender
{
    setSetting(kSettingDriveSounds, @([sender state] == NSControlStateValueOn));
}

- (void)driveIdleMuteChanged:(NSButton *)sender
{
    setSetting(kSettingDriveIdleMute, @([sender state] == NSControlStateValueOn));
}

- (void)printerSoundsChanged:(NSButton *)sender
{
    setSetting(kSettingPrinterSounds, @([sender state] == NSControlStateValueOn));
}

- (void)ramDiskChanged:(NSButton *)sender
{
    setSetting(kSettingRamDisk, @([sender state] == NSControlStateValueOn));
}

- (void)t32FastClockChanged:(NSButton *)sender
{
    setSetting(kSettingT32FastClock, @([sender state] == NSControlStateValueOn));
}

- (void)debuggerChanged:(NSButton *)sender
{
    setSetting(kSettingDebugger, @([sender state] == NSControlStateValueOn));
}

// The bundled ROMs, the user's last ROM file if any, and Other…, as in
// Machine → System ROM. Each item but Other… holds its ROM's name.
- (void)updateSystemRom
{
    [_systemRom removeAllItems];

    for (int i = 0; i < kSystemRomCount; i++) {
        [_systemRom addItemWithTitle:systemRomTitle(i)];
        [[_systemRom lastItem] setRepresentedObject:systemRomName(i)];
    }

    [[_systemRom menu] addItem:[NSMenuItem separatorItem]];
    NSString *file = settingString(kSettingSystemRomFile);

    if (file) {
        [_systemRom addItemWithTitle:[file lastPathComponent]];
        [[_systemRom lastItem] setRepresentedObject:file];
        [[_systemRom lastItem] setToolTip:file];
    }

    [_systemRom addItemWithTitle:localized(@"Other…")];
    NSInteger index = [_systemRom indexOfItemWithRepresentedObject:settingString(kSettingSystemRom)];
    [_systemRom selectItemAtIndex:index >= 0 ? index : systemRomIndex(kDefaultSystemRom)];
}

- (void)systemRomChanged:(NSPopUpButton *)sender
{
    NSString *rom = [[sender selectedItem] representedObject];

    if (rom) {
        setSetting(kSettingSystemRom, rom);
        return;
    }

    // Other…: show the ROM in use until a file is chosen. The app delegate
    // runs the panel, as for the menu item.
    [self updateSystemRom];
    [NSApp sendAction:@selector(chooseSystemRomFile:) to:nil from:sender];
}

// None, the user's last expansion ROM file if any, and Other…, as in
// Machine → Expansion ROM. None holds NSNull and the file its path.
- (void)updateExpansionRom
{
    [_expansionRom removeAllItems];
    [_expansionRom addItemWithTitle:localized(@"None")];
    [[_expansionRom lastItem] setRepresentedObject:[NSNull null]];
    [[_expansionRom menu] addItem:[NSMenuItem separatorItem]];
    NSString *file = settingString(kSettingExpansionRomFile);

    if (file) {
        [_expansionRom addItemWithTitle:[file lastPathComponent]];
        [[_expansionRom lastItem] setRepresentedObject:file];
        [[_expansionRom lastItem] setToolTip:file];
    }

    [_expansionRom addItemWithTitle:localized(@"Other…")];
    NSString *current = settingString(kSettingExpansionRom);
    NSInteger index = current ? [_expansionRom indexOfItemWithRepresentedObject:current] : 0;
    [_expansionRom selectItemAtIndex:MAX(index, 0)];
}

- (void)expansionRomChanged:(NSPopUpButton *)sender
{
    id rom = [[sender selectedItem] representedObject];

    if (rom == [NSNull null]) {
        [[NSUserDefaults standardUserDefaults] removeObjectForKey:kSettingExpansionRom];
        return;
    }

    if (rom) {
        setSetting(kSettingExpansionRom, rom);
        return;
    }

    // Other…: as for the system ROM.
    [self updateExpansionRom];
    [NSApp sendAction:@selector(chooseExpansionRomFile:) to:nil from:sender];
}

- (void)languageChanged:(NSPopUpButton *)sender
{
    id code = languageCodes()[[sender indexOfSelectedItem]];
    setSettingLanguage(code == [NSNull null] ? nil : code);
}

// The Profile pop-up's items: the bundled profiles, then the user's, read
// afresh, with the current one chosen and marked (modified) when the
// settings differ from it, or Custom when it is gone. Profiles are chosen
// and saved only with CRT Effects on; Save only into the user's own.
- (void)updateProfiles
{
    BOOL crt = settingBool(kSettingCRTEffects);
    CRTProfile *current = currentProfile();
    NSArray *user = userProfiles();
    [_profile removeAllItems];
    NSMenu *menu = [_profile menu];

    NSMenuItem *selected = nil;

    if (!current) {
        selected = [menu addItemWithTitle:localized(@"Custom") action:NULL keyEquivalent:@""];
        [selected setEnabled:NO];
        [menu addItem:[NSMenuItem separatorItem]];
    }

    for (NSArray *group in @[bundledProfiles(), user]) {
        if (group == user && [user count] > 0) {
            [menu addItem:[NSMenuItem separatorItem]];
        }

        for (CRTProfile *profile in group) {
            NSMenuItem *item = [menu addItemWithTitle:[profile title] action:NULL keyEquivalent:@""];
            [item setRepresentedObject:profile];

            if (current && [[profile name] isEqualToString:[current name]]) {
                [item setTitle:currentProfileTitle()];
                selected = item;
            }
        }
    }

    [_profile selectItem:selected];
    [_profile setEnabled:crt];
    [_profileLabel setTextColor:crt ? [NSColor labelColor] : [NSColor disabledControlTextColor]];
    [_saveProfile setEnabled:crt && current && ![current bundled] && profileModified(current)];
    [_saveProfileAs setEnabled:crt];
}

// Profiles added or changed in Finder show when the window is back.
- (void)windowDidBecomeKey:(NSNotification *)notification
{
    [self updateProfiles];
}

- (void)profileChanged:(NSPopUpButton *)sender
{
    CRTProfile *profile = [[sender selectedItem] representedObject];

    if (profile) {
        applyProfile(profile);
    }

    [self updateProfiles];
}

- (void)saveProfile:(NSButton *)sender
{
    saveCurrentProfile();
    [self updateProfiles];
}

- (void)saveProfileAs:(NSButton *)sender
{
    saveProfileAs();
    [self updateProfiles];
}

- (void)showProfiles:(NSButton *)sender
{
    showProfilesFolder();
}

- (void)sliderChanged:(NSSlider *)sender
{
    setSetting([sender identifier], @([sender doubleValue]));
}

@end
