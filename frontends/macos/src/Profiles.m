#pragma once

#import <AppKit/AppKit.h>

#import "Core.m"
#import "Settings.m"
#import "Snapshots.m"
#import "Strings.m"

// CRT profiles (spec §6.9): the picture's settings, all but CRT Effects,
// kept as small INI files that any platform's Juku reads. The bundled
// ones, in the app's Resources/CRT Profiles, are read-only: choosing one
// always gives its own values. The user's own are in Application
// Support/Juku/CRT Profiles, where Show Profiles in Finder opens; a file's
// name is its profile's. Default is the bundled profile the CRT settings'
// defaults come from. The files' format is the core's
// (core/src/crt/profile.rs), which reads and writes them.

static NSString *const kProfileExtension = @"jukucrt";
static NSString *const kDefaultProfile = @"Default";

// The settings of a profile's numbers, in the core's order (JukuProfileValues).
static NSArray<NSString *> *profileNumberSettings(void)
{
    return @[ kSettingBrightness, kSettingContrast, kSettingHPosition, kSettingVPosition, kSettingHSize, kSettingVSize,
              kSettingHLinearity, kSettingVLinearity, kSettingPincushion, kSettingScanlines, kSettingGlow, kSettingRoom ];
}

// The settings a profile holds: every one a file can. Zoom is set by
// choosing it only if it restores Zoom (kSettingRestoreZoom).
static NSArray<NSString *> *profileSettingKeys(void)
{
    return [profileNumberSettings() arrayByAddingObjectsFromArray:@[ kSettingZoom, kSettingRestoreZoom, kSettingMaterial, kSettingEnvironment,
                                                                     kSettingGlassReflections ]];
}

@interface CRTProfile: NSObject

@property(nonatomic, readonly) NSString *name;      // the file's name without its extension
@property(nonatomic, readonly) BOOL bundled;
@property(nonatomic, readonly) NSURL *url;
@property(nonatomic, readonly) NSDictionary<NSString *, id> *values;    // by setting key

// The name to show: a bundled profile's in the UI's language.
- (NSString *)title;

@end

@implementation CRTProfile

- (instancetype)initWithName:(NSString *)name bundled:(BOOL)bundled url:(NSURL *)url values:(NSDictionary *)values
{
    if ((self = [super init])) {
        _name = name;
        _bundled = bundled;
        _url = url;
        _values = values;
    }

    return self;
}

- (NSString *)title
{
    return _bundled ? localized(_name) : _name;
}

@end

// The profile settings `values`, by setting key, as the core holds them.
static JukuProfileValues profileValues(NSDictionary<NSString *, id> *values)
{
    JukuProfileValues v = { 0 };
    NSArray *numbers = profileNumberSettings();

    for (int i = 0; i < JukuProfileNumbers; i++) {
        v.numbers[i] = [values[numbers[i]] doubleValue];
    }

    v.zoom = (uint32_t)MAX([values[kSettingZoom] integerValue], 0);
    v.material = (uint32_t)MAX([values[kSettingMaterial] integerValue], 0);
    v.environment = (uint32_t)MAX([values[kSettingEnvironment] integerValue], 0);
    v.glassReflections = [values[kSettingGlassReflections] boolValue];
    v.restoreZoom = [values[kSettingRestoreZoom] boolValue];
    return v;
}

// The profile settings `v`, by setting key.
static NSDictionary<NSString *, id> *profileDictionary(const JukuProfileValues *v)
{
    NSMutableDictionary *values = [NSMutableDictionary dictionary];
    NSArray *numbers = profileNumberSettings();

    for (int i = 0; i < JukuProfileNumbers; i++) {
        values[numbers[i]] = @(v->numbers[i]);
    }

    values[kSettingZoom] = @((int)v->zoom);
    values[kSettingMaterial] = @((int)v->material);
    values[kSettingEnvironment] = @((int)v->environment);
    values[kSettingGlassReflections] = @(v->glassReflections);
    values[kSettingRestoreZoom] = @(v->restoreZoom);
    return values;
}

// The settings a profile file sets, by setting key, held to their ranges;
// what it leaves out, or gives in a form not understood, takes `fallback`'s
// value, or with nil the Default profile's own. Nil if the file cannot be
// read or has no [Profile] section with a known key.
static NSDictionary<NSString *, id> *readProfileFile(NSURL *url, NSDictionary *fallback)
{
    NSData *data = [NSData dataWithContentsOfURL:url];
    JukuProfileValues base = profileValues(fallback ?: @{});
    JukuProfileValues values;

    if (!data || !juku_crt_profile_read([data bytes], [data length], fallback ? &base : NULL, &values)) {
        return nil;
    }

    return profileDictionary(&values);
}

// The file for `values`, by setting key.
static NSData *profileFileData(NSDictionary *values)
{
    JukuProfileValues v = profileValues(values);
    NSMutableData *data = [NSMutableData dataWithLength:juku_crt_profile_write(&v, NULL, 0)];
    juku_crt_profile_write(&v, [data mutableBytes], [data length]);
    return data;
}

static NSURL *bundledProfilesFolder(void)
{
    return [[NSBundle mainBundle] URLForResource:@"CRT Profiles" withExtension:nil];
}

// The user's profiles folder, made if needed; nil if it cannot be.
static NSURL *userProfilesFolder(void)
{
    return supportFolder(@"CRT Profiles");
}

static NSArray<NSURL *> *profileFiles(NSURL *folder)
{
    NSArray *urls = folder ? [[NSFileManager defaultManager] contentsOfDirectoryAtURL:folder includingPropertiesForKeys:nil
                                                                              options:NSDirectoryEnumerationSkipsHiddenFiles error:nil] : nil;
    NSMutableArray *files = [NSMutableArray array];

    for (NSURL *url in urls) {
        if ([[[url pathExtension] lowercaseString] isEqualToString:kProfileExtension]) {
            [files addObject:url];
        }
    }

    [files sortUsingComparator:^NSComparisonResult(NSURL *a, NSURL *b) {
        return [[[a URLByDeletingPathExtension] lastPathComponent] localizedStandardCompare:[[b URLByDeletingPathExtension] lastPathComponent]];
    }];
    return files;
}

// The bundled profiles, Default first; nil-free.
static NSArray<CRTProfile *> *bundledProfiles(void)
{
    static NSArray *profiles;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSMutableArray *list = [NSMutableArray array];
        NSURL *defaultURL = [[bundledProfilesFolder() URLByAppendingPathComponent:kDefaultProfile] URLByAppendingPathExtension:kProfileExtension];
        NSDictionary *defaults = readProfileFile(defaultURL, nil);

        if (defaults) {
            [list addObject:[[CRTProfile alloc] initWithName:kDefaultProfile bundled:YES url:defaultURL values:defaults]];
        } else {
            NSLog(@"ERROR: The bundled profile %@ cannot be read", kDefaultProfile);
        }

        for (NSURL *url in profileFiles(bundledProfilesFolder())) {
            NSString *name = [[url URLByDeletingPathExtension] lastPathComponent];
            NSDictionary *values = [name isEqualToString:kDefaultProfile] ? nil : readProfileFile(url, defaults);

            if (values) {
                [list addObject:[[CRTProfile alloc] initWithName:name bundled:YES url:url values:values]];
            }
        }

        profiles = list;
    });
    return profiles;
}

static CRTProfile *defaultProfile(void)
{
    return [bundledProfiles() firstObject];
}

// A bundled profile's name, in either of its forms, compared without case.
static BOOL isBundledProfileName(NSString *name)
{
    for (CRTProfile *profile in bundledProfiles()) {
        if ([name caseInsensitiveCompare:[profile name]] == NSOrderedSame || [name caseInsensitiveCompare:[profile title]] == NSOrderedSame) {
            return YES;
        }
    }

    return NO;
}

// The user's profiles, read now, so files added or changed in Finder count
// at once. Unreadable files and those with a bundled profile's name are
// left out.
static NSArray<CRTProfile *> *userProfiles(void)
{
    NSMutableArray *list = [NSMutableArray array];

    for (NSURL *url in profileFiles(userProfilesFolder())) {
        NSString *name = [[url URLByDeletingPathExtension] lastPathComponent];
        NSDictionary *values = isBundledProfileName(name) ? nil : readProfileFile(url, [defaultProfile() values]);

        if (values) {
            [list addObject:[[CRTProfile alloc] initWithName:name bundled:NO url:url values:values]];
        }
    }

    return list;
}

// The settings' defaults are the Default profile's.
static void registerDefaultProfile(void)
{
    NSMutableDictionary *defaults = [NSMutableDictionary dictionaryWithDictionary:[defaultProfile() values] ?: @{}];
    defaults[kSettingProfile] = kDefaultProfile;
    [[NSUserDefaults standardUserDefaults] registerDefaults:defaults];
}

// The profile last chosen or saved, nil if it is gone.
static CRTProfile *currentProfile(void)
{
    NSString *name = settingString(kSettingProfile);

    for (CRTProfile *profile in [bundledProfiles() arrayByAddingObjectsFromArray:userProfiles()]) {
        if ([[profile name] isEqualToString:name]) {
            return profile;
        }
    }

    return nil;
}

// The current settings, by setting key, as a profile holds them.
static NSDictionary<NSString *, id> *currentProfileValues(void)
{
    NSMutableDictionary *values = [NSMutableDictionary dictionary];

    for (NSString *key in profileSettingKeys()) {
        if ([key isEqualToString:kSettingZoom] || [key isEqualToString:kSettingEnvironment] || [key isEqualToString:kSettingMaterial]) {
            values[key] = @(settingInteger(key));
        } else if ([key isEqualToString:kSettingGlassReflections] || [key isEqualToString:kSettingRestoreZoom]) {
            values[key] = @(settingBool(key));
        } else {
            values[key] = @(settingDouble(key));
        }
    }

    return values;
}

// The settings differ from `profile`'s: a number by more than its file keeps
// (six digits), anything else at all, but Zoom only if the profile restores
// it.
static BOOL profileModified(CRTProfile *profile)
{
    JukuProfileValues current = profileValues(currentProfileValues());
    JukuProfileValues values = profileValues([profile values]);
    return juku_crt_profile_differs(&current, &values);
}

// Choosing `profile`: its settings, Zoom only if it restores it.
static void applyProfile(CRTProfile *profile)
{
    BOOL zoom = [[profile values][kSettingRestoreZoom] boolValue];

    [[profile values] enumerateKeysAndObjectsUsingBlock:^(NSString *key, id value, BOOL *stop) {
        if (zoom || ![key isEqualToString:kSettingZoom]) {
            setSetting(key, value);
        }
    }];
    setSetting(kSettingProfile, [profile name]);
}

// The title of the current profile, as the menu and the Display pane show
// it: with (modified) after it when the settings differ, or Custom when it
// is gone.
static NSString *currentProfileTitle(void)
{
    CRTProfile *profile = currentProfile();

    if (!profile) {
        return localized(@"Custom");
    }

    return profileModified(profile) ? [NSString stringWithFormat:localized(@"%@ (modified)"), [profile title]] : [profile title];
}

static void showProfileAlert(NSString *format, NSString *name)
{
    NSAlert *alert = [[NSAlert alloc] init];
    [alert setMessageText:[NSString stringWithFormat:localized(format), name]];
    [alert runModal];
}

static BOOL writeProfile(NSString *name)
{
    NSURL *folder = userProfilesFolder();
    NSURL *url = [[folder URLByAppendingPathComponent:name] URLByAppendingPathExtension:kProfileExtension];
    NSData *data = profileFileData(currentProfileValues());

    if (!folder || ![data writeToURL:url atomically:YES]) {
        showProfileAlert(@"The profile “%@” could not be saved.", name);
        return NO;
    }

    setSetting(kSettingProfile, name);
    return YES;
}

// Save: the current settings into the current profile, which is the user's.
static void saveCurrentProfile(void)
{
    CRTProfile *profile = currentProfile();

    if (profile && ![profile bundled]) {
        writeProfile([profile name]);
    }
}

// A name a file can have on any platform: no path separators, no
// characters Windows does not allow, no leading dot.
static BOOL validProfileName(NSString *name)
{
    NSCharacterSet *bad = [NSCharacterSet characterSetWithCharactersInString:@"/\\:*?\"<>|"];
    return [name length] > 0 && [name length] <= 100 && ![name hasPrefix:@"."]
        && [name rangeOfCharacterFromSet:bad].location == NSNotFound;
}

// Save As…: asks for a name and saves the current settings under it.
static void saveProfileAs(void)
{
    NSAlert *alert = [[NSAlert alloc] init];
    [alert setMessageText:localized(@"Save Profile As")];
    [alert setInformativeText:localized(@"The picture's settings, all but CRT Effects, become a profile of your own.")];
    [alert addButtonWithTitle:localized(@"Save")];
    [alert addButtonWithTitle:localized(@"Cancel")];
    NSTextField *field = [[NSTextField alloc] initWithFrame:NSMakeRect(0, 0, 240, 24)];
    CRTProfile *current = currentProfile();
    [field setStringValue:current && ![current bundled] ? [current name] : @""];
    [field setPlaceholderString:localized(@"Profile Name")];
    [alert setAccessoryView:field];
    [[alert window] setInitialFirstResponder:field];

    while ([alert runModal] == NSAlertFirstButtonReturn) {
        NSString *name = [[field stringValue] stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];

        if (!validProfileName(name)) {
            showProfileAlert(@"“%@” cannot be a profile's name.", name);
            continue;
        }

        if (isBundledProfileName(name)) {
            showProfileAlert(@"“%@” is the name of a bundled profile. Choose another name.", name);
            continue;
        }

        NSURL *url = [[userProfilesFolder() URLByAppendingPathComponent:name] URLByAppendingPathExtension:kProfileExtension];

        if ([[NSFileManager defaultManager] fileExistsAtPath:[url path]]) {
            NSAlert *replace = [[NSAlert alloc] init];
            [replace setAlertStyle:NSAlertStyleWarning];
            [replace setMessageText:[NSString stringWithFormat:localized(@"A profile named “%@” already exists. Replace it?"), name]];
            [replace addButtonWithTitle:localized(@"Replace")];
            [replace addButtonWithTitle:localized(@"Cancel")];

            if ([replace runModal] != NSAlertFirstButtonReturn) {
                continue;
            }
        }

        writeProfile(name);
        return;
    }
}

static void showProfilesFolder(void)
{
    NSURL *folder = userProfilesFolder();

    if (folder) {
        [[NSWorkspace sharedWorkspace] openURL:folder];
    }
}

// The View menu's CRT Profile submenu, filled each time it opens: the
// bundled profiles, the user's, and the commands. The Display pane's
// Profile pop-up has the same profiles (SettingsWindow.m).
@interface ProfileMenu: NSObject<NSMenuDelegate>

- (NSMenu *)menu;

@end

@implementation ProfileMenu {
    NSMenu *_menu;
}

- (NSMenu *)menu
{
    if (!_menu) {
        _menu = [[NSMenu alloc] initWithTitle:localized(@"CRT Profile")];
        [_menu setDelegate:self];
    }

    return _menu;
}

- (void)menuNeedsUpdate:(NSMenu *)menu
{
    [menu removeAllItems];
    CRTProfile *current = currentProfile();
    NSArray *user = userProfiles();

    for (NSArray *group in @[bundledProfiles(), user]) {
        if (group == user && [user count] > 0) {
            [menu addItem:[NSMenuItem separatorItem]];
        }

        for (CRTProfile *profile in group) {
            NSMenuItem *item = [menu addItemWithTitle:[profile title] action:@selector(chooseProfile:) keyEquivalent:@""];
            [item setTarget:self];
            [item setRepresentedObject:profile];

            if ([[profile name] isEqualToString:[current name]]) {
                [item setState:profileModified(profile) ? NSControlStateValueMixed : NSControlStateValueOn];
            }
        }
    }

    [menu addItem:[NSMenuItem separatorItem]];
    [[menu addItemWithTitle:localized(@"Save Profile") action:@selector(saveProfile:) keyEquivalent:@""] setTarget:self];
    [[menu addItemWithTitle:localized(@"Save Profile As…") action:@selector(saveProfileAs:) keyEquivalent:@""] setTarget:self];
    [[menu addItemWithTitle:localized(@"Show Profiles in Finder") action:@selector(showProfiles:) keyEquivalent:@""] setTarget:self];
    [menu addItem:[NSMenuItem separatorItem]];
    [menu addItemWithTitle:localized(@"Display Settings…") action:@selector(showDisplaySettings:) keyEquivalent:@""];
}

// Profiles are chosen and saved only with CRT Effects on, which is what
// they are for; the folder can always be shown.
- (BOOL)validateMenuItem:(NSMenuItem *)item
{
    BOOL crt = settingBool(kSettingCRTEffects);

    if ([item action] == @selector(saveProfile:)) {
        CRTProfile *current = currentProfile();
        return crt && current && ![current bundled] && profileModified(current);
    }

    if ([item action] == @selector(showProfiles:)) {
        return YES;
    }

    return crt;
}

- (void)chooseProfile:(NSMenuItem *)sender
{
    applyProfile([sender representedObject]);
}

- (void)saveProfile:(id)sender
{
    saveCurrentProfile();
}

- (void)saveProfileAs:(id)sender
{
    saveProfileAs();
}

- (void)showProfiles:(id)sender
{
    showProfilesFolder();
}

@end
