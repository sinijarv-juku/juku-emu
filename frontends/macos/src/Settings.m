#pragma once

#import <Foundation/Foundation.h>

static NSString *const kSettingCRTEffects = @"CRTEffects";
static NSString *const kSettingPincushion = @"CRTPincushion";            // the picture's bow, 0–2: in … straight (1) … out, as measured (CRTShared.h, kPictureBow)
static NSString *const kSettingScanlines = @"CRTScanlines";
static NSString *const kSettingGlow = @"CRTGlow";
static NSString *const kSettingMaterial = @"CRTMaterial";                 // the monitor's plastic: kMaterialSatin, kMaterialGlossy or kMaterialMatte (CRTShared.h)
static NSString *const kSettingRoom = @"CRTRoom";                         // the room light, 0–1
static NSString *const kSettingEnvironment = @"CRTEnvironment";           // the room round the monitor: 0 at home, 1 at school, 2 at home at night (CRTShared.h)
static NSString *const kSettingGlassReflections = @"CRTGlassReflections"; // the glass mirrors the room in front of the monitor
static NSString *const kSettingProfile = @"CRTProfile";                   // the CRT profile last chosen or saved, by name (Profiles.m)
static NSString *const kSettingZoom = @"CRTZoom";                         // how much of the monitor shows: 0 the glass alone … 4 all of it (CRTShared.h)
static NSString *const kSettingRestoreZoom = @"CRTRestoreZoom";           // the CRT profile sets Zoom when chosen (Profiles.m)
static NSString *const kSettingBrightness = @"CRTBlackLevel";            // the control grid's voltage, 0–1: 0.5 is cutoff
static NSString *const kSettingContrast = @"CRTContrast";                 // the video amplifier's gain, 0.25–1.3: 1 is nominal
static NSString *const kSettingHPosition = @"CRTHPosition";               // the raster's place and size, 0–2: left … centered (1) … right (CRTShared.h, kPositionRange)
static NSString *const kSettingVPosition = @"CRTVPosition";               // down … centered (1) … up
static NSString *const kSettingHSize = @"CRTHSize";                       // narrower … nominal (1) … wider (kSizeRange)
static NSString *const kSettingVSize = @"CRTVSize";                       // shorter … nominal (1) … taller
static NSString *const kSettingHLinearity = @"CRTHLinearity";             // edges magnified … even (1) … middle magnified (CRTShared.h, kLinearityRange)
static NSString *const kSettingVLinearity = @"CRTVLinearity";             // the same down
static NSString *const kSettingMouseSensitivity = @"MouseSensitivity";   // Juku counts per point
static NSString *const kSettingKeyClick = @"KeyClick";                   // RomBios key click on/off
static NSString *const kSettingDriveSounds = @"DriveSounds";             // floppy drive sounds on/off
static NSString *const kSettingDriveSoundsVolume = @"DriveSoundsVolume"; // 0–2, 1 = the recordings' level halved
static NSString *const kSettingDriveSoundsSpread = @"DriveSoundsSpread"; // 0–1: how far apart A: and B: are heard
static NSString *const kSettingDriveIdleMute = @"DriveIdleMute";         // the motor fades out 10 s after the last disk command
static NSString *const kSettingPrinterSounds = @"PrinterSounds";         // the printer's sounds on/off
static NSString *const kSettingPrinterSoundsVolume = @"PrinterSoundsVolume"; // 0–2, 1 = the recording's level halved
static NSString *const kSettingPrinterSoundsWidth = @"PrinterSoundsWidth";   // 0–1: how wide the head is heard along the line
static NSString *const kSettingT32FastClock = @"T32FastClock";           // timer T3.2 at 1.23 MHz instead of the frame rate
static NSString *const kSettingRamDisk = @"RAMDisk";                   // the board has the RAM disk, EKDOS's drive C:
static NSString *const kSettingDebugger = @"AcceptDebugger";             // the debug server listens (spec §12.3)
static NSString *const kSettingDebuggerPort = @"DebuggerPort";           // its TCP port on 127.0.0.1
static NSString *const kSettingSystemRom = @"SystemROM";                 // bundled ROM name or file path (Roms.m)
static NSString *const kSettingSystemRomFile = @"SystemROMFile";         // the user's last ROM file, a path
static NSString *const kSettingExpansionRom = @"ExpansionROM";           // path of the plugged-in expansion ROM; absent = none
static NSString *const kSettingExpansionRomFile = @"ExpansionROMFile";   // the user's last expansion ROM file
static NSString *const kSettingRecentDisks = @"RecentDisks";             // bookmarks, newest first
static NSString *const kSettingDrives = @"Drives";                       // the disks in A: and B: (Disks.m)
static NSString *const kSettingSnapshotKey = @"SnapshotKey";             // 64 random bytes sealing snapshots' file links (Snapshots.m)
static NSString *const kSettingKeyboardTags = @"KeyboardTags";           // Mac key tags on the keyboard window's keys: where different, all, off
static NSString *const kSettingPrinterNewestFirst = @"PrinterNewestFirst"; // the Printer window lists the pages newest first
static NSString *const kSettingLanguages = @"AppleLanguages";            // macOS per-app language, read at launch

static NSString *const kDefaultSystemRom = @"ekta37";

// User preferences in NSUserDefaults. Read on every frame; the values are
// cached by NSUserDefaults, so this is cheap.
@interface Settings: NSObject

+ (void)registerDefaults;

@end

@implementation Settings

+ (void)registerDefaults
{
    [[NSUserDefaults standardUserDefaults] registerDefaults:@{
        kSettingCRTEffects: @YES,
        // The settings a CRT profile holds, Zoom among them, take their
        // defaults from the bundled Default profile (Profiles.m,
        // registerDefaultProfile).
        kSettingMouseSensitivity: @0.5,
        kSettingKeyClick: @YES,
        kSettingDriveSounds: @YES,
        kSettingDriveSoundsVolume: @1.0,
        kSettingDriveSoundsSpread: @0.25,
        kSettingDriveIdleMute: @NO,
        kSettingPrinterSounds: @YES,
        kSettingPrinterSoundsVolume: @1.0,
        kSettingPrinterSoundsWidth: @0.32,
        kSettingT32FastClock: @NO,
        kSettingRamDisk: @NO,
        kSettingDebugger: @NO,
        kSettingDebuggerPort: @5104,
        kSettingSystemRom: kDefaultSystemRom,
    }];
}

@end

static BOOL settingBool(NSString *key)
{
    return [[NSUserDefaults standardUserDefaults] boolForKey:key];
}

static NSString *settingString(NSString *key)
{
    return [[NSUserDefaults standardUserDefaults] stringForKey:key];
}

static NSInteger settingInteger(NSString *key)
{
    return [[NSUserDefaults standardUserDefaults] integerForKey:key];
}

static double settingDouble(NSString *key)
{
    return [[NSUserDefaults standardUserDefaults] doubleForKey:key];
}

static void setSetting(NSString *key, id value)
{
    [[NSUserDefaults standardUserDefaults] setObject:value forKey:key];
}

// Show Test Pattern (spec §7.3a): the test pattern in place of the Juku's
// picture. It hides the picture, so it is not a setting kept in the
// defaults: it lasts until it is turned off or the app quits.
static NSNotificationName const kTestPatternDidChangeNotification = @"JukuTestPatternDidChange";
static BOOL gTestPatternShown;

static BOOL testPatternShown(void)
{
    return gTestPatternShown;
}

static void setTestPatternShown(BOOL shown)
{
    gTestPatternShown = shown;
    [[NSNotificationCenter defaultCenter] postNotificationName:kTestPatternDidChangeNotification object:nil];
}

// The UI language chosen for this app ("en", "et"), or nil to follow the
// system. Read from the app's own domain: a plain lookup would return the
// system-wide list. System Settings → Language & Region → Applications writes
// the same key.
static NSString *settingLanguage(void)
{
    NSString *domain = [[NSBundle mainBundle] bundleIdentifier];
    id languages = [[[NSUserDefaults standardUserDefaults] persistentDomainForName:domain] objectForKey:kSettingLanguages];

    if (![languages isKindOfClass:[NSArray class]] || [languages count] == 0) {
        return nil;
    }

    id first = [languages firstObject];
    return [first isKindOfClass:[NSString class]] ? first : nil;
}

static void setSettingLanguage(NSString *language)
{
    NSUserDefaults *defaults = [NSUserDefaults standardUserDefaults];

    if (language) {
        [defaults setObject:@[language] forKey:kSettingLanguages];
    } else {
        [defaults removeObjectForKey:kSettingLanguages];
    }
}
