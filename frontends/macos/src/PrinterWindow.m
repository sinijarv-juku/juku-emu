#pragma once

#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

#import "Core.m"
#import "KeyboardView.m"
#import "Settings.m"
#import "Strings.m"

// Window → Printer (spec §6.10): the sheet in the emulated Epson FX-800
// coming out of it as it is printed, with the head over the line, and in a
// sidebar the pages printed, which can be shown in the printer's place,
// exported as PDF or PNG, and removed. The printing itself, and the pictures and files, are the core's
// (core/src/printer/).

// The sheet's units: 1/1440" across, 1/432" down.
static const double kSheetX = 1440, kSheetY = 432;

static BOOL isLight(NSAppearance *appearance)
{
    NSAppearanceName name = [appearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]];
    return ![name isEqualToString:NSAppearanceNameDarkAqua];
}

// A grey picture, 255 the paper, as an image.
static CGImageRef greyImage(NSData *pixels, size_t width, size_t height)
{
    CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)[pixels copy]);
    CGColorSpaceRef grey = CGColorSpaceCreateWithName(kCGColorSpaceGenericGrayGamma2_2);
    CGImageRef image = CGImageCreate(width, height, 8, 8, width, grey, (CGBitmapInfo)kCGImageAlphaNone, provider, NULL, true,
                                     kCGRenderingIntentDefault);
    CGColorSpaceRelease(grey);
    CGDataProviderRelease(provider);
    return image;
}

// A printed sheet, which the window holds once the core has given it up.
@interface PrintedPage: NSObject
@property(nonatomic, readonly) JukuSheet *sheet;
// Its place in the order printed, from 1, counted again when pages are removed.
@property(nonatomic) NSInteger number;
- (instancetype)initWithSheet:(JukuSheet *)sheet number:(NSInteger)number;
// The sheet at `dpi`, as an image the size of the paper in points.
- (NSImage *)imageAtDpi:(uint32_t)dpi;
@property(nonatomic, readonly) NSImage *thumbnail;
@end

@implementation PrintedPage {
    NSImage *_thumbnail;
}

- (instancetype)initWithSheet:(JukuSheet *)sheet number:(NSInteger)number
{
    self = [super init];

    if (self) {
        _sheet = sheet;
        _number = number;
    }

    return self;
}

- (void)dealloc
{
    juku_sheet_free(_sheet);
}

- (NSImage *)imageAtDpi:(uint32_t)dpi
{
    size_t width = 0, height = 0;
    juku_sheet_size(_sheet, dpi, &width, &height);
    NSMutableData *pixels = [NSMutableData dataWithLength:width * height];
    memset([pixels mutableBytes], 255, width * height);
    juku_sheet_draw(_sheet, dpi, [pixels mutableBytes], width, height);
    CGImageRef cg = greyImage(pixels, width, height);
    NSImage *image = [[NSImage alloc] initWithCGImage:cg size:NSMakeSize(width * 72.0 / dpi, height * 72.0 / dpi)];
    CGImageRelease(cg);
    return image;
}

// At 72 dpi: drawn smaller, the dots still show as grey text.
- (NSImage *)thumbnail
{
    if (!_thumbnail) {
        _thumbnail = [self imageAtDpi:72];
    }

    return _thumbnail;
}

@end

// The sheet's picture is kept in bands of this many rows, each an image of
// its own: new strikes make only their bands' images again, and Core
// Animation, which keeps an image's texture while the image is the same,
// copies only those to the GPU.
static const size_t kBandRows = 64;

// The printer seen from the front, with the sheet coming up out of it and
// the top of the head moving along the line. The printer is the core's
// picture (core/src/printer/drawing.rs), replayed in two layers with the
// keyboard's replayer; the sheet's picture goes between them, drawn by the
// core as it is printed. The core times the head and the paper as the real
// printer moves them, so the view only draws them where it says.
@interface PaperView: NSView
- (instancetype)initWithMachine:(JukuMachine *)machine;
// Draws the whole sheet again, as after a snapshot is opened.
- (void)reload;
@end

@implementation PaperView {
    JukuMachine *_machine;
    CADisplayLink *_displayLink;
    JukuPrinterState _state;
    uint32_t _sheet;            // the sheet the picture is of
    size_t _drawn;              // its strikes in the picture
    uint32_t _dpi;
    size_t _width, _height;
    NSMutableData *_pixels;
    NSMutableArray *_bands;     // the picture's bands as CGImages, NSNull where to be made again
    JukuPrinterState _shown;    // the head's place as last drawn
    NSMutableData *_picture;    // reused between draws
    // The picture's back layer, drawn for one size of the view in pixels:
    // it changes only with the size and with light or dark mode, and
    // replaying it, the paper separator's ribs with their gradients, takes
    // longer than the rest.
    CGImageRef _behind;
    NSSize _behindSize;
    BOOL _behindLight;
}

- (instancetype)initWithMachine:(JukuMachine *)machine
{
    self = [super initWithFrame:NSMakeRect(0, 0, 640, 320)];

    if (self) {
        _machine = machine;
        _sheet = UINT32_MAX;
        _bands = [NSMutableArray array];
        _picture = [NSMutableData dataWithLength:16384];
        [self setClipsToBounds:YES];
    }

    return self;
}

- (void)dealloc
{
    CGImageRelease(_behind);
}

- (BOOL)isFlipped
{
    return YES;
}

// Its scroll view never scrolls, so nothing is drawn ahead for it.
+ (BOOL)isCompatibleWithResponsiveScrolling
{
    return NO;
}

// At most 120 frames a second, on a display that shows more: the head
// crosses the sheet at 20 inches a second, a third of an inch in a 60th of
// a second, so it moves in jumps at lower rates, and drawing more often
// costs the main thread, which runs the machine, for little to see.
- (void)viewDidMoveToWindow
{
    [_displayLink invalidate];
    _displayLink = nil;

    if ([self window]) {
        _displayLink = [self displayLinkWithTarget:self selector:@selector(displayLinkFired:)];
        [_displayLink setPreferredFrameRateRange:CAFrameRateRangeMake(30, 120, 120)];
        [_displayLink addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
    }
}

- (void)reload
{
    _sheet = UINT32_MAX;
}

// Points to a drawing unit: the picture is as wide as the view.
- (CGFloat)scale
{
    return NSWidth([self bounds]) / juku_printer_picture_width();
}

- (JukuPrinterScene)scene
{
    return (JukuPrinterScene){
        .height = (float)(NSHeight([self bounds]) / [self scale]),
        .sheet_width = (float)_state.width,
        .sheet_height = (float)_state.height,
        .head_x = (float)_state.head_x,
        .head_y = (float)_state.head_y,
        .light = isLight([self effectiveAppearance]),
    };
}

- (void)displayLinkFired:(CADisplayLink *)link
{
    if (!([[self window] occlusionState] & NSWindowOcclusionStateVisible)) {
        return;
    }

    juku_printer_state(_machine, &_state);
    // The sheet at the screen's resolution: pixels to an inch.
    uint32_t dpi = (uint32_t)MAX(30, round(25.4 * [self scale] * [[self window] backingScaleFactor]));

    BOOL changed = NO;

    if (_state.sheet != _sheet || dpi != _dpi) {
        _sheet = _state.sheet;
        _dpi = dpi;
        _width = (size_t)round(_state.width * dpi / kSheetX);
        _height = (size_t)round(_state.height * dpi / kSheetY);
        _pixels = [NSMutableData dataWithLength:_width * _height];
        memset([_pixels mutableBytes], 255, _width * _height);
        [_bands removeAllObjects];

        for (size_t row = 0; row < _height; row += kBandRows) {
            [_bands addObject:[NSNull null]];
        }

        _drawn = 0;
        changed = YES;
    }

    if (_state.strikes > _drawn) {
        size_t rows[2];
        juku_printer_draw(_machine, _drawn, _dpi, [_pixels mutableBytes], _width, _height, rows);
        _drawn = _state.strikes;

        for (size_t band = rows[0] / kBandRows; band * kBandRows < rows[1]; band++) {
            _bands[band] = [NSNull null];
            changed = YES;
        }
    }

    BOOL moving = _state.head_x != _shown.head_x || _state.head_y != _shown.head_y;
    _shown = _state;

    if (changed || moving) {
        [self setNeedsDisplay:YES];
    }
}

// A band of the sheet's picture, made again after strikes changed it.
- (CGImageRef)band:(size_t)band
{
    if (_bands[band] == [NSNull null]) {
        size_t top = band * kBandRows, rows = MIN(kBandRows, _height - top);
        NSData *pixels = [NSData dataWithBytes:(const uint8_t *)[_pixels bytes] + top * _width length:rows * _width];
        _bands[band] = CFBridgingRelease(greyImage(pixels, _width, rows));
    }

    return (__bridge CGImageRef)_bands[band];
}

// The back layer at the view's size in pixels, drawn the first time and
// again only when the size or the mode changes, in the window's color space.
- (CGImageRef)behindLayer:(const JukuPrinterScene *)scene
{
    CGFloat backing = [[self window] backingScaleFactor] ?: 1;
    NSSize size = NSMakeSize(ceil(NSWidth([self bounds]) * backing), ceil(NSHeight([self bounds]) * backing));

    if (_behind && NSEqualSizes(size, _behindSize) && scene->light == _behindLight) {
        return _behind;
    }

    CGImageRelease(_behind);
    _behind = NULL;
    _behindSize = size;
    _behindLight = scene->light;
    CGColorSpaceRef space = [[[self window] colorSpace] CGColorSpace];
    CGColorSpaceRef sRGB = space ? NULL : CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef bitmap = CGBitmapContextCreate(NULL, (size_t)size.width, (size_t)size.height, 8, 0, space ?: sRGB,
                                                (CGBitmapInfo)kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little);
    CGColorSpaceRelease(sRGB);

    if (!bitmap) {
        return NULL;
    }

    // Flipped, in drawing units, as -drawRect: draws.
    CGFloat scale = [self scale];
    CGContextTranslateCTM(bitmap, 0, size.height);
    CGContextScaleCTM(bitmap, backing * scale, -backing * scale);
    [NSGraphicsContext saveGraphicsState];
    [NSGraphicsContext setCurrentContext:[NSGraphicsContext graphicsContextWithCGContext:bitmap flipped:YES]];
    [self drawLayer:JukuPrinterBehind scene:scene];
    [NSGraphicsContext restoreGraphicsState];
    _behind = CGBitmapContextCreateImage(bitmap);
    CGContextRelease(bitmap);
    return _behind;
}

// One layer of the picture, in drawing units.
- (void)drawLayer:(uint32_t)layer scene:(const JukuPrinterScene *)scene
{
    size_t length = juku_printer_picture(scene, layer, [_picture mutableBytes], [_picture length]);

    if (length > [_picture length]) {
        [_picture setLength:length];
        juku_printer_picture(scene, layer, [_picture mutableBytes], length);
    }

    drawPicture([_picture bytes], length, nil);
}

- (void)drawRect:(NSRect)dirtyRect
{
    if (_state.width <= 0) {
        juku_printer_state(_machine, &_state);
    }

    CGContextRef cg = [[NSGraphicsContext currentContext] CGContext];
    JukuPrinterScene scene = [self scene];
    CGFloat scale = [self scale];
    NSRect bounds = [self bounds];
    CGImageRef behind = [self behindLayer:&scene];

    if (behind) {
        // Pixel for pixel; a flipped view, so the image is drawn upright.
        CGContextSaveGState(cg);
        CGContextTranslateCTM(cg, 0, NSHeight(bounds));
        CGContextScaleCTM(cg, 1, -1);
        CGContextSetInterpolationQuality(cg, kCGInterpolationNone);
        CGFloat backing = [[self window] backingScaleFactor] ?: 1;
        CGContextDrawImage(cg, CGRectMake(0, NSHeight(bounds) - _behindSize.height / backing, _behindSize.width / backing,
                                          _behindSize.height / backing),
                           behind);
        CGContextRestoreGState(cg);
    }

    CGContextSaveGState(cg);
    CGContextScaleCTM(cg, scale, scale);

    if (!behind) {
        [self drawLayer:JukuPrinterBehind scene:&scene];
    }

    // The sheet, white where nothing is printed yet.
    float r[4];
    juku_printer_paper(&scene, r);
    CGRect paper = CGRectMake(r[0], r[1], r[2], r[3]);
    CGContextSetFillColorWithColor(cg, [[NSColor whiteColor] CGColor]);
    CGContextFillRect(cg, paper);

    // The bands in view. Their edges are not smoothed, so that two bands
    // meet on a pixel's edge, with neither a gap nor an overlap between
    // them.
    CGFloat row = CGRectGetHeight(paper) / MAX(_height, 1);
    CGContextSaveGState(cg);
    CGContextSetShouldAntialias(cg, false);
    CGContextSetInterpolationQuality(cg, kCGInterpolationHigh);

    for (size_t band = 0; band < [_bands count]; band++) {
        CGFloat top = CGRectGetMinY(paper) + band * kBandRows * row;
        CGFloat bottom = CGRectGetMinY(paper) + MIN((band + 1) * kBandRows, _height) * row;

        if (bottom <= 0 || top >= scene.height) {
            continue;
        }

        // A flipped view: the image is drawn upright.
        CGContextSaveGState(cg);
        CGContextTranslateCTM(cg, CGRectGetMinX(paper), bottom);
        CGContextScaleCTM(cg, 1, -1);
        CGContextDrawImage(cg, CGRectMake(0, 0, CGRectGetWidth(paper), bottom - top), [self band:band]);
        CGContextRestoreGState(cg);
    }

    CGContextRestoreGState(cg);
    [self drawLayer:JukuPrinterFront scene:&scene];
    CGContextRestoreGState(cg);
}

@end

// The list in the sidebar: the printer, and under it the pages printed, as
// small pictures as wide as the sidebar allows. A click on a page shows it
// in the printer's place, and a click on the printer shows the printer.
@interface PageStackView: NSView
@property(nonatomic, copy) NSArray<PrintedPage *> *pages;
@property(nonatomic, copy) NSSet<PrintedPage *> *selection;
// The page shown, or nil for the printer.
@property(nonatomic, strong) PrintedPage *shown;
@property(nonatomic, copy) void (^selectionChanged)(void);
@property(nonatomic, copy) void (^show)(PrintedPage *page);
@property(nonatomic, copy) NSMenu * (^contextMenu)(void);
// Lays the list out for the size of its scroll view.
- (void)layOut;
// Scrolls the list so that a page, with its number, is in view.
- (void)scrollToPage:(PrintedPage *)page;
@end

@implementation PageStackView {
    // Where a Shift-click's range starts: the page last clicked.
    PrintedPage *_anchor;
}

// Around the pictures, and what a selected one's background covers.
static const CGFloat kThumbMargin = 28, kThumbGap = 14, kLabel = 20, kSelected = 6;
static const CGFloat kSheetShape = 297.0 / 210, kPrinterShape = 0.6;

- (BOOL)isFlipped
{
    return YES;
}

- (CGFloat)thumbWidth
{
    return MAX(NSWidth([self bounds]) - 2 * kThumbMargin, 60);
}

- (NSRect)printerRect
{
    CGFloat width = [self thumbWidth];
    return NSMakeRect(kThumbMargin, kSelected + 2, width, round(width * kPrinterShape));
}

// Where the pages start, under the printer.
- (CGFloat)pagesTop
{
    return NSMaxY([self printerRect]) + kLabel + kThumbGap;
}

- (NSRect)rectForIndex:(NSInteger)i
{
    CGFloat width = [self thumbWidth], height = round(width * kSheetShape);
    return NSMakeRect(kThumbMargin, [self pagesTop] + i * (height + kLabel + kThumbGap), width, height);
}

- (void)layOut
{
    NSScrollView *scroll = [self enclosingScrollView];
    NSSize clip = [[scroll contentView] bounds].size;
    NSEdgeInsets insets = [scroll contentInsets];
    // The pictures' sizes follow the width.
    [self setFrameSize:NSMakeSize(clip.width, NSHeight([self frame]))];
    CGFloat bottom = NSMinY([self rectForIndex:(NSInteger)[_pages count]]);
    [self setFrameSize:NSMakeSize(clip.width, MAX(bottom, clip.height - insets.top - insets.bottom))];
    [self setNeedsDisplay:YES];
}

- (void)setPages:(NSArray<PrintedPage *> *)pages
{
    _pages = [pages copy];
    // Pages removed are not selected.
    NSMutableSet *kept = [_selection mutableCopy];
    [kept intersectSet:[NSSet setWithArray:_pages]];
    _selection = [kept copy] ?: [NSSet set];
    [self layOut];
}

- (void)setSelection:(NSSet<PrintedPage *> *)selection
{
    _selection = [selection copy] ?: [NSSet set];
    _anchor = [_selection count] == 1 ? [_selection anyObject] : [_selection count] == 0 ? nil : _anchor;
    [self setNeedsDisplay:YES];
}

- (void)setShown:(PrintedPage *)shown
{
    _shown = shown;
    [self setNeedsDisplay:YES];
}

// What the background of a selected picture covers: the picture and its label.
static NSRect selectedRect(NSRect picture)
{
    NSRect rect = NSInsetRect(picture, -kSelected, -kSelected);
    rect.size.height += kLabel - 2;
    return rect;
}

- (void)scrollToPage:(PrintedPage *)page
{
    NSUInteger i = [_pages indexOfObject:page];

    if (i != NSNotFound) {
        [self scrollRectToVisible:NSInsetRect(selectedRect([self rectForIndex:(NSInteger)i]), 0, -4)];
    }
}

- (NSInteger)indexAt:(NSPoint)point
{
    for (NSInteger i = 0; i < (NSInteger)[_pages count]; i++) {
        if (NSPointInRect(point, selectedRect([self rectForIndex:i]))) {
            return i;
        }
    }

    return -1;
}

static void drawPageLabel(NSString *text, NSRect under, BOOL selected)
{
    NSDictionary *label = @{
        NSFontAttributeName: [NSFont systemFontOfSize:[NSFont smallSystemFontSize]],
        NSForegroundColorAttributeName: selected ? [NSColor whiteColor] : [NSColor secondaryLabelColor],
    };
    NSSize size = [text sizeWithAttributes:label];
    [text drawAtPoint:NSMakePoint(round(NSMidX(under) - size.width / 2), NSMaxY(under) + 4) withAttributes:label];
}

// The accent color in light mode, where the selection color, a darker shade
// of it, is heavy beside the light sidebar.
static void drawPageSelected(NSRect rect)
{
    BOOL light = isLight([NSAppearance currentDrawingAppearance]);
    [(light ? [NSColor controlAccentColor] : [NSColor selectedContentBackgroundColor]) setFill];
    [[NSBezierPath bezierPathWithRoundedRect:selectedRect(rect) xRadius:8 yRadius:8] fill];
}

// The printer: its symbol on a tile.
- (void)drawPrinter
{
    NSRect printer = [self printerRect];
    BOOL selected = _shown == nil;

    if (selected) {
        drawPageSelected(printer);
    }

    // Selected in light mode, the tile is lighter than its background.
    BOOL bright = selected && isLight([self effectiveAppearance]);
    [[NSColor colorWithWhite:bright ? 1 : 0.5 alpha:0.2] setFill];
    [[NSBezierPath bezierPathWithRoundedRect:printer xRadius:4 yRadius:4] fill];
    NSColor *ink = selected ? [NSColor whiteColor] : [NSColor secondaryLabelColor];
    NSImageSymbolConfiguration *config = [[NSImageSymbolConfiguration configurationWithPointSize:32 weight:NSFontWeightRegular]
        configurationByApplyingConfiguration:[NSImageSymbolConfiguration configurationWithHierarchicalColor:ink]];
    NSImage *symbol = [[NSImage imageWithSystemSymbolName:@"printer" accessibilityDescription:localized(@"Printer")] imageWithSymbolConfiguration:config];
    NSSize size = [symbol size];
    [symbol drawInRect:NSMakeRect(round(NSMidX(printer) - size.width / 2), round(NSMidY(printer) - size.height / 2), size.width, size.height)
              fromRect:NSZeroRect
             operation:NSCompositingOperationSourceOver
              fraction:1
        respectFlipped:YES
                 hints:nil];
    drawPageLabel(localized(@"Printer"), printer, selected);
}

- (void)drawRect:(NSRect)dirtyRect
{
    [self drawPrinter];

    if ([_pages count] == 0) {
        NSMutableParagraphStyle *centered = [[NSMutableParagraphStyle alloc] init];
        [centered setAlignment:NSTextAlignmentCenter];
        NSDictionary *wrapped = @{
            NSFontAttributeName: [NSFont systemFontOfSize:[NSFont systemFontSize]],
            NSForegroundColorAttributeName: [NSColor secondaryLabelColor],
            NSParagraphStyleAttributeName: centered,
        };
        NSString *text = localized(@"Printed pages come here.");
        NSRect box = NSInsetRect([self bounds], 16, 0);
        NSRect used = [text boundingRectWithSize:NSMakeSize(NSWidth(box), CGFLOAT_MAX) options:NSStringDrawingUsesLineFragmentOrigin
                                      attributes:wrapped];
        CGFloat top = [self pagesTop];
        box.origin.y = round(top + (NSHeight([self bounds]) - top - NSHeight(used)) / 2);
        box.size.height = ceil(NSHeight(used));
        [text drawWithRect:box options:NSStringDrawingUsesLineFragmentOrigin attributes:wrapped];
        return;
    }

    for (NSInteger i = 0; i < (NSInteger)[_pages count]; i++) {
        NSRect rect = [self rectForIndex:i];

        if (!NSIntersectsRect(selectedRect(rect), dirtyRect)) {
            continue;
        }

        BOOL selected = [_selection containsObject:_pages[i]];

        if (selected) {
            drawPageSelected(rect);
        }

        NSShadow *shadow = [[NSShadow alloc] init];
        [shadow setShadowOffset:NSMakeSize(0, -1)];
        [shadow setShadowBlurRadius:3];
        [shadow setShadowColor:[NSColor colorWithWhite:0 alpha:0.35]];
        [NSGraphicsContext saveGraphicsState];
        [shadow set];
        [[NSColor whiteColor] setFill];
        NSRectFill(rect);
        [NSGraphicsContext restoreGraphicsState];
        [[_pages[i] thumbnail] drawInRect:rect fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:YES hints:@{
            NSImageHintInterpolation: @(NSImageInterpolationHigh),
        }];
        drawPageLabel([NSString stringWithFormat:localized(@"Page %ld"), (long)[_pages[i] number]], rect, selected);
    }
}

- (void)select:(NSSet<PrintedPage *> *)selection
{
    if (![selection isEqualToSet:_selection]) {
        _selection = [selection copy];
        [self setNeedsDisplay:YES];

        if (_selectionChanged) {
            _selectionChanged();
        }
    }
}

- (void)showPage:(PrintedPage *)page
{
    if (_show) {
        _show(page);
    }
}

// On a page, as in Finder: a click selects that page alone, Command-click adds a page or
// takes it away, and Shift-click selects the pages from the one last
// clicked to this one; the page clicked is shown.
- (void)mouseDown:(NSEvent *)event
{
    NSPoint point = [self convertPoint:[event locationInWindow] fromView:nil];
    NSInteger i = [self indexAt:point];

    if (i < 0) {
        if (NSPointInRect(point, selectedRect([self printerRect]))) {
            _anchor = nil;
            [self select:[NSSet set]];
            [self showPage:nil];
        }

        return;
    }

    PrintedPage *page = _pages[i];
    NSEventModifierFlags flags = [event modifierFlags];
    NSInteger anchor = _anchor ? (NSInteger)[_pages indexOfObject:_anchor] : NSNotFound;

    if (flags & NSEventModifierFlagCommand) {
        NSMutableSet *selection = [_selection mutableCopy];
        _anchor = page;

        if (![selection containsObject:page]) {
            [selection addObject:page];
            [self select:selection];
            [self showPage:page];
            return;
        }

        [selection removeObject:page];
        [self select:selection];

        // The page shown taken away: another selected one, or the printer.
        if (page == _shown) {
            PrintedPage *other = nil;

            for (PrintedPage *p in _pages) {
                if ([selection containsObject:p]) {
                    other = p;
                    break;
                }
            }

            [self showPage:other];
        }
    } else if ((flags & NSEventModifierFlagShift) && anchor != NSNotFound) {
        NSRange range = NSMakeRange((NSUInteger)MIN(anchor, i), (NSUInteger)labs(anchor - i) + 1);
        [self select:[NSSet setWithArray:[_pages subarrayWithRange:range]]];
        [self showPage:page];
    } else {
        _anchor = page;
        [self select:[NSSet setWithObject:page]];
        [self showPage:page];
    }
}

// A right click on a page not selected selects and shows it alone; on one
// selected, the menu is for all of them.
- (NSMenu *)menuForEvent:(NSEvent *)event
{
    NSInteger i = [self indexAt:[self convertPoint:[event locationInWindow] fromView:nil]];

    if (i < 0) {
        return nil;
    }

    if (![_selection containsObject:_pages[i]]) {
        _anchor = _pages[i];
        [self select:[NSSet setWithObject:_pages[i]]];
        [self showPage:_pages[i]];
    }

    return _contextMenu ? _contextMenu() : nil;
}

@end

// The page in the viewer: the sheet, with a margin of the viewer's grey
// round it, at the size of the paper in points. The window has the keyboard
// while it is shown or after a click on it, for the arrow keys, which turn
// the pages, Command-+ and Command-−, which zoom, and Esc, which shows the
// printer.
@interface PageCanvas: NSView
@property(nonatomic, strong) NSImage *image;
@property(nonatomic, copy) void (^turn)(NSInteger by);
@property(nonatomic, copy) void (^zoom)(CGFloat by);
@property(nonatomic, copy) void (^back)(void);
@end

@implementation PageCanvas

static const CGFloat kCanvasMargin = 16;

- (BOOL)isFlipped
{
    return YES;
}

- (BOOL)acceptsFirstResponder
{
    return YES;
}

- (BOOL)needsPanelToBecomeKey
{
    return YES;
}

- (void)setImage:(NSImage *)image
{
    _image = image;
    NSSize size = [image size];
    [self setFrameSize:NSMakeSize(size.width + 2 * kCanvasMargin, size.height + 2 * kCanvasMargin)];
    [self setNeedsDisplay:YES];
}

- (void)drawRect:(NSRect)dirtyRect
{
    NSRect page = NSMakeRect(kCanvasMargin, kCanvasMargin, [_image size].width, [_image size].height);
    NSShadow *shadow = [[NSShadow alloc] init];
    [shadow setShadowOffset:NSMakeSize(0, -2)];
    [shadow setShadowBlurRadius:6];
    [shadow setShadowColor:[NSColor colorWithWhite:0 alpha:0.5]];
    [NSGraphicsContext saveGraphicsState];
    [shadow set];
    [[NSColor whiteColor] setFill];
    NSRectFill(page);
    [NSGraphicsContext restoreGraphicsState];
    [_image drawInRect:page fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:YES hints:@{
        NSImageHintInterpolation: @(NSImageInterpolationHigh),
    }];
}

// Esc, which would close the panel.
- (void)cancelOperation:(id)sender
{
    if (_back) {
        _back();
    }
}

- (void)keyDown:(NSEvent *)event
{
    NSString *keys = [event charactersIgnoringModifiers];
    unichar key = [keys length] > 0 ? [keys characterAtIndex:0] : 0;

    if (key == NSLeftArrowFunctionKey && _turn) {
        _turn(-1);
    } else if (key == NSRightArrowFunctionKey && _turn) {
        _turn(1);
    } else if (key == 0x1B) {
        [self cancelOperation:nil];
    } else {
        [super keyDown:event];
    }
}

- (BOOL)performKeyEquivalent:(NSEvent *)event
{
    NSEventModifierFlags flags = [event modifierFlags] & NSEventModifierFlagDeviceIndependentFlagsMask;
    NSString *keys = [event charactersIgnoringModifiers];

    if ((flags & ~NSEventModifierFlagShift) == NSEventModifierFlagCommand && _zoom && [[self window] firstResponder] == self) {
        if ([keys isEqualToString:@"+"] || [keys isEqualToString:@"="]) {
            _zoom(1.25);
            return YES;
        }

        if ([keys isEqualToString:@"-"]) {
            _zoom(0.8);
            return YES;
        }
    }

    return [super performKeyEquivalent:event];
}

@end

// Scrolls to the top of the document, under the toolbar's edge.
static void scrollToTop(NSScrollView *scroll)
{
    CGFloat top = [scroll contentInsets].top / [scroll magnification];
    [[scroll contentView] scrollToPoint:NSMakePoint(NSMinX([[scroll contentView] bounds]), -top)];
    [scroll reflectScrolledClipView:[scroll contentView]];
}

// Keeps the page in the middle of the view while it is smaller than it: of
// the part of the view that the toolbar does not cover.
@interface CenteringClipView: NSClipView
@end

@implementation CenteringClipView

- (NSRect)constrainBoundsRect:(NSRect)proposedBounds
{
    NSRect bounds = [super constrainBoundsRect:proposedBounds];
    NSRect document = [[self documentView] frame];
    CGFloat top = [self contentInsets].top * NSHeight([self bounds]) / MAX(NSHeight([self frame]), 1);

    if (NSWidth(bounds) > NSWidth(document)) {
        bounds.origin.x = round((NSWidth(document) - NSWidth(bounds)) / 2);
    }

    if (NSHeight(bounds) - top > NSHeight(document)) {
        bounds.origin.y = round((NSHeight(document) - NSHeight(bounds) - top) / 2);
    }

    return bounds;
}

@end

// Holds the printer still, with its top under the toolbar.
@interface FixedClipView: NSClipView
@end

@implementation FixedClipView

- (NSRect)constrainBoundsRect:(NSRect)proposedBounds
{
    proposedBounds.origin = NSZeroPoint;
    return proposedBounds;
}

@end

typedef NS_ENUM(NSInteger, PageFit) {
    PageFitWidth,
    PageFitPage,
    PageFitNone,     // zoomed by hand
};

// A printed page, large, in the printer's place. The controls in the
// toolbar turn the pages and zoom, to the page's width (as it is first
// shown), to the whole page, or in and out; pinching zooms too.
@interface PageViewer: NSObject
// `pages` gives the pages in the order printed.
- (instancetype)initWithPages:(NSArray<PrintedPage *> * (^)(void))pages;
@property(nonatomic, readonly) NSView *view;
// The toolbar's items for the page: turning, zooming and fitting.
@property(nonatomic, readonly) NSArray<NSToolbarItem *> *items;
// Asks for another page to be shown, by Previous or Next, or with nil for
// the printer.
@property(nonatomic, copy) void (^turned)(PrintedPage *page);
// Shows a page, or with nil none, while the printer is shown.
- (void)showPage:(PrintedPage *)page;
// After pages were printed or removed.
- (void)pagesChanged;
// Gives the window the keyboard, for the page's keys.
- (void)takeKeyboard;
@end

@implementation PageViewer {
    NSArray<PrintedPage *> * (^_pages)(void);
    NSScrollView *_scroll;
    PageCanvas *_canvas;
    PrintedPage *_page;         // the page shown, or nil for the printer
    PrintedPage *_drawn;        // the page on the canvas
    PageFit _fit;
    NSToolbarItemGroup *_turn;
    NSToolbarItemGroup *_zoom;
    NSToolbarItemGroup *_fitControl;
}

// 200 dpi: the dots are round on a Retina screen up to about 1.4×.
static const uint32_t kViewerDpi = 200;

static NSImage *symbol(NSString *name, NSString *description)
{
    return [NSImage imageWithSystemSymbolName:name accessibilityDescription:localized(description)];
}

// Buttons of the toolbar that belong together, each with a symbol and a
// title, which is its tooltip and its item in the toolbar's overflow menu.
static NSToolbarItemGroup *toolbarGroup(NSString *identifier, NSArray<NSString *> *symbols, NSArray<NSString *> *titles,
                                        NSToolbarItemGroupSelectionMode mode, id target, SEL action)
{
    NSMutableArray *images = [NSMutableArray array], *labels = [NSMutableArray array];

    for (NSUInteger i = 0; i < [symbols count]; i++) {
        [images addObject:symbol(symbols[i], titles[i])];
        [labels addObject:localized(titles[i])];
    }

    NSToolbarItemGroup *group = [NSToolbarItemGroup groupWithItemIdentifier:identifier images:images selectionMode:mode labels:labels
                                                                     target:target
                                                                     action:action];
    [group setAutovalidates:NO];

    for (NSUInteger i = 0; i < [labels count]; i++) {
        [[group subitems][i] setToolTip:labels[i]];
        [[group subitems][i] setAutovalidates:NO];
    }

    return group;
}

- (instancetype)initWithPages:(NSArray<PrintedPage *> * (^)(void))pages
{
    self = [super init];

    if (self) {
        _pages = [pages copy];
        _fit = PageFitWidth;
        __weak PageViewer *weakSelf = self;
        _canvas = [[PageCanvas alloc] initWithFrame:NSZeroRect];
        [_canvas setTurn:^(NSInteger by) {
            [weakSelf turnBy:by];
        }];
        [_canvas setZoom:^(CGFloat by) {
            [weakSelf zoomBy:by];
        }];
        [_canvas setBack:^{
            [weakSelf goBack];
        }];
        _scroll = [[NSScrollView alloc] initWithFrame:NSZeroRect];
        [_scroll setContentView:[[CenteringClipView alloc] initWithFrame:NSZeroRect]];
        [_scroll setDocumentView:_canvas];
        [_scroll setHasVerticalScroller:YES];
        [_scroll setHasHorizontalScroller:YES];
        [_scroll setAutohidesScrollers:YES];
        [_scroll setAllowsMagnification:YES];
        [_scroll setMinMagnification:0.25];
        [_scroll setMaxMagnification:6];
        // In light mode the printer's wall (`WALL_LIGHT`, printer::drawing).
        [_scroll setBackgroundColor:[NSColor colorWithName:nil dynamicProvider:^(NSAppearance *appearance) {
            return isLight(appearance) ? [NSColor colorWithSRGBRed:0xD3 / 255.0 green:0xD6 / 255.0 blue:0xDA / 255.0 alpha:1]
                                       : [NSColor colorWithWhite:0.3 alpha:1];
        }]];
        [_scroll setPostsFrameChangedNotifications:YES];
        NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
        [center addObserver:self selector:@selector(magnified:) name:NSScrollViewDidEndLiveMagnifyNotification object:_scroll];
        [center addObserver:self selector:@selector(resized:) name:NSViewFrameDidChangeNotification object:_scroll];

        _view = _scroll;

        _turn = toolbarGroup(@"turn", @[@"chevron.left", @"chevron.right"], @[@"Previous Page", @"Next Page"],
                             NSToolbarItemGroupSelectionModeMomentary, self, @selector(turnClicked:));
        _zoom = toolbarGroup(@"zoom", @[@"minus.magnifyingglass", @"plus.magnifyingglass"], @[@"Zoom Out", @"Zoom In"],
                             NSToolbarItemGroupSelectionModeMomentary, self, @selector(zoomClicked:));
        _fitControl = toolbarGroup(@"fit", @[@"rectangle.portrait.arrowtriangle.2.outward", @"arrow.left.and.right.square"],
                                   @[@"Fit Page", @"Fit Width"], NSToolbarItemGroupSelectionModeSelectAny, self, @selector(fitClicked:));
        // The first into the overflow menu: the sidebar turns the pages too.
        [_turn setVisibilityPriority:NSToolbarItemVisibilityPriorityLow];
        _items = @[_turn, _zoom, _fitControl];
        [self updateControls];
    }

    return self;
}

- (void)dealloc
{
    [[NSNotificationCenter defaultCenter] removeObserver:self];
}

- (void)updateControls
{
    NSArray<PrintedPage *> *pages = _pages();
    NSUInteger i = _page ? [pages indexOfObject:_page] : NSNotFound;
    [[_turn subitems][0] setEnabled:i != NSNotFound && i > 0];
    [[_turn subitems][1] setEnabled:i != NSNotFound && i + 1 < [pages count]];

    for (NSToolbarItem *item in [[_zoom subitems] arrayByAddingObjectsFromArray:[_fitControl subitems]]) {
        [item setEnabled:_page != nil];
    }

    [_fitControl setSelected:[self fits:PageFitPage] atIndex:0];
    [_fitControl setSelected:[self fits:PageFitWidth] atIndex:1];
}

- (void)turnClicked:(NSToolbarItemGroup *)sender
{
    [self turnBy:[sender selectedIndex] == 0 ? -1 : 1];
}

- (void)zoomClicked:(NSToolbarItemGroup *)sender
{
    [self zoomBy:[sender selectedIndex] == 0 ? 0.8 : 1.25];
}

// Whether a page is shown fitted so.
- (BOOL)fits:(PageFit)fit
{
    return _page && _fit == fit;
}

// One of the two is on, or neither while the page is zoomed by hand, which
// a group that selects one cannot show. So the group lets each be turned on
// and off, and the one clicked is the one that has changed.
- (void)fitClicked:(NSToolbarItemGroup *)sender
{
    _fit = [sender isSelectedAtIndex:0] != [self fits:PageFitPage] ? PageFitPage : PageFitWidth;
    [self fitKeepingTop:YES];
    [self updateControls];
}

// ---- Pages

- (void)showPage:(PrintedPage *)page
{
    if (page != _page) {
        _page = page;
    }

    if (page && page != _drawn) {
        _drawn = page;
        [_canvas setImage:[page imageAtDpi:kViewerDpi]];
        [_view layoutSubtreeIfNeeded];
        [self fitKeepingTop:NO];
        scrollToTop(_scroll);
    }

    [self updateControls];
}

- (void)goBack
{
    if (_turned) {
        _turned(nil);
    }
}

- (void)takeKeyboard
{
    [[_canvas window] makeKeyWindow];
    [[_canvas window] makeFirstResponder:_canvas];
}

- (void)turnBy:(NSInteger)by
{
    NSArray<PrintedPage *> *pages = _pages();
    NSInteger i = (NSInteger)[pages indexOfObject:_page] + by;

    if (_page && i >= 0 && i < (NSInteger)[pages count] && _turned) {
        _turned(pages[i]);
    }
}

- (void)pagesChanged
{
    [self updateControls];
}

// ---- Zoom

// The magnification that fits the page, or its width, to the view.
- (void)fitKeepingTop:(BOOL)keepTop
{
    if (_fit == PageFitNone || !_page) {
        return;
    }

    // The part of the view that the toolbar does not cover.
    NSSize view = [_scroll contentSize];
    CGFloat top = [_scroll contentInsets].top;
    view.height -= top;
    NSSize page = [_canvas frame].size;
    CGFloat across = view.width / page.width;
    CGFloat magnification = _fit == PageFitWidth ? across : MIN(across, view.height / page.height);
    NSClipView *clip = [_scroll contentView];
    CGFloat line = NSMinY([clip bounds]) + top / [_scroll magnification];
    [_scroll setMagnification:magnification];

    if (keepTop) {
        [clip scrollToPoint:[clip constrainBoundsRect:NSMakeRect(0, line - top / magnification, NSWidth([clip bounds]), NSHeight([clip bounds]))].origin];
        [_scroll reflectScrolledClipView:clip];
    }
}

- (void)zoomBy:(CGFloat)by
{
    NSRect visible = [_scroll documentVisibleRect];
    _fit = PageFitNone;
    [_scroll setMagnification:[_scroll magnification] * by centeredAtPoint:NSMakePoint(NSMidX(visible), NSMidY(visible))];
    [self updateControls];
}

- (void)magnified:(NSNotification *)notification
{
    _fit = PageFitNone;
    [self updateControls];
}

- (void)resized:(NSNotification *)notification
{
    [self fitKeepingTop:YES];
}

@end

@interface PrinterWindow: NSObject<NSWindowDelegate, NSToolbarDelegate>
- (instancetype)initWithMachine:(JukuMachine *)machine;
// Shows the window, or closes it if it is open.
- (void)toggle;
@property(nonatomic, readonly) BOOL visible;
// Takes the pages the core has printed. It runs on a timer, and must run
// before a snapshot replaces the printer.
- (void)collect;
// After a snapshot is opened: the sheet in the printer is another.
- (void)machineRestored;
@end

// The sidebar's width at first, and as it can be dragged.
static const CGFloat kSidebarWidth = 200, kSidebarMin = 160, kSidebarMax = 320;
// The printer's, or a page's, least width.
static const CGFloat kPrinterMin = 340;

@implementation PrinterWindow {
    JukuMachine *_machine;
    NSPanel *_window;
    NSVisualEffectView *_glass;                 // the sidebar's frosted glass
    PaperView *_paper;
    NSScrollView *_printer;                     // the printer's view, under the toolbar
    PageStackView *_stack;
    NSMenuToolbarItem *_order;
    NSToolbarItem *_export;
    NSButton *_remove;
    NSMutableArray<PrintedPage *> *_pages;      // in the order printed
    PageViewer *_viewer;
    PrintedPage *_shown;                        // the page shown, or nil for the printer
    NSTimer *_timer;
}

- (instancetype)initWithMachine:(JukuMachine *)machine
{
    self = [super init];

    if (self) {
        _machine = machine;
        _pages = [NSMutableArray array];
        // A few times a second, whether the window is open or not.
        _timer = [NSTimer timerWithTimeInterval:0.25 target:self selector:@selector(collect) userInfo:nil repeats:YES];
        [[NSRunLoop mainRunLoop] addTimer:_timer forMode:NSRunLoopCommonModes];
    }

    return self;
}

- (BOOL)visible
{
    return [_window isVisible];
}

- (void)toggle
{
    if ([_window isVisible]) {
        [_window performClose:nil];
        return;
    }

    if (!_window) {
        [self build];

        if (![_window setFrameUsingName:@"Printer"]) {
            [self placeFirstTime];
        }

        [_window setFrameAutosaveName:@"Printer"];
    }

    [self collect];
    [_window orderFront:nil];
}

// The first time, the window takes most of the height of the emulator
// window's screen, with a margin above and below, so that much of the sheet
// shows, and is 1.19 times as wide as it is tall.
- (void)placeFirstTime
{
    NSScreen *screen = [[NSApp mainWindow] screen] ?: [NSScreen mainScreen];
    NSRect visible = [screen visibleFrame];
    NSRect frame = NSInsetRect(visible, 0, round(NSHeight(visible) * 0.06));
    frame.size.width = MIN(round(NSHeight(frame) * 1.19), NSWidth(visible));
    frame.origin.x = NSMinX(visible) + round((NSWidth(visible) - NSWidth(frame)) / 2);
    [_window setFrame:frame display:NO];
}

- (void)collect
{
    BOOL added = NO;

    for (JukuSheet *sheet; (sheet = juku_printer_take(_machine));) {
        [_pages addObject:[[PrintedPage alloc] initWithSheet:sheet number:(NSInteger)[_pages count] + 1]];
        added = YES;
    }

    if (added && _stack) {
        [self showPages];
        [self updateButtons];
        [_stack scrollToPage:[_pages lastObject]];
    }
}

- (void)machineRestored
{
    [_paper reload];
}

static NSButton *button(NSString *title, id target, SEL action)
{
    NSButton *b = [NSButton buttonWithTitle:localized(title) target:target action:action];
    [b setControlSize:NSControlSizeLarge];

    if (@available(macOS 26, *)) {
        [b setBezelStyle:NSBezelStyleGlass];
    }

    return b;
}

static NSViewController *controller(NSView *view)
{
    NSViewController *controller = [[NSViewController alloc] init];
    [controller setView:view];
    return controller;
}

// Subviews that fill `view`, up to the window's top edge, under the toolbar.
static void fill(NSView *view, NSArray<NSView *> *subviews)
{
    for (NSView *subview in subviews) {
        [subview setFrame:[view bounds]];
        [subview setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
        [view addSubview:subview];
    }
}

// The window is laid out as Preview's is, but with the sidebar on the right:
// Preview's holds what the window shows, and this one what the printer has
// put out. It reaches from the top of the window to its bottom, and it and
// what is beside it, the printer or a page, scroll under the toolbar.
- (void)build
{
    // A panel that becomes key only for what needs the keyboard (the save
    // panel), so that the emulator window keeps it and typing goes on.
    _window = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 560 + kSidebarWidth, 620)
                                         styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable |
                                                   NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskFullSizeContentView
                                           backing:NSBackingStoreBuffered
                                             defer:YES];
    [_window setBecomesKeyOnlyIfNeeded:YES];
    [_window setFloatingPanel:NO];
    [_window setHidesOnDeactivate:NO];
    [_window setTitle:localized(@"Printer")];
    [_window setReleasedWhenClosed:NO];
    [_window setDelegate:self];

    NSSplitViewItem *sidebar = [NSSplitViewItem inspectorWithViewController:controller([self buildSidebar])];
    [sidebar setMinimumThickness:kSidebarMin];
    [sidebar setMaximumThickness:kSidebarMax];
    [sidebar setCanCollapse:NO];
    NSSplitViewItem *content = [NSSplitViewItem splitViewItemWithViewController:controller([self buildContent])];
    [content setMinimumThickness:kPrinterMin];
    [self addButtonsTo:sidebar];
    NSSplitViewController *split = [[NSSplitViewController alloc] init];
    [split addSplitViewItem:content];
    [split addSplitViewItem:sidebar];
    [_window setContentViewController:split];
    [_window setContentSize:NSMakeSize(560 + kSidebarWidth, 620)];
    [_window setContentMinSize:NSMakeSize(kPrinterMin + kSidebarMin, 400)];
    [[split splitView] setPosition:560 ofDividerAtIndex:0];
    [[split splitView] setAutosaveName:@"Printer"];

    _order = [[NSMenuToolbarItem alloc] initWithItemIdentifier:@"order"];
    [_order setImage:symbol(@"arrow.up.arrow.down", @"Sort Order")];
    [_order setLabel:localized(@"Sort Order")];
    [_order setToolTip:[_order label]];
    NSMenu *orders = [[NSMenu alloc] initWithTitle:@""];
    [orders addItemWithTitle:localized(@"Oldest First") action:@selector(orderChanged:) keyEquivalent:@""];
    [orders addItemWithTitle:localized(@"Newest First") action:@selector(orderChanged:) keyEquivalent:@""];

    for (NSMenuItem *item in [orders itemArray]) {
        [item setTarget:self];
        [item setTag:[orders indexOfItem:item]];
    }

    [_order setMenu:orders];
    _export = [[NSToolbarItem alloc] initWithItemIdentifier:@"export"];
    [_export setImage:symbol(@"square.and.arrow.up", @"Export…")];
    [_export setBordered:YES];
    [_export setAutovalidates:NO];
    [_export setTarget:self];
    [_export setAction:@selector(exportPages:)];

    NSToolbar *toolbar = [[NSToolbar alloc] initWithIdentifier:@"Printer"];
    [toolbar setDelegate:self];
    [toolbar setDisplayMode:NSToolbarDisplayModeIconOnly];
    [toolbar setAllowsUserCustomization:NO];
    [_window setToolbarStyle:NSWindowToolbarStyleUnified];
    [_window setToolbar:toolbar];

    [[_window contentView] layoutSubtreeIfNeeded];
    [self showPages];
    [self updateButtons];
    scrollToTop([_stack enclosingScrollView]);
}

// The printer and the pages, over frosted glass.
- (NSView *)buildSidebar
{
    __weak PrinterWindow *weakSelf = self;
    _stack = [[PageStackView alloc] initWithFrame:NSZeroRect];
    [_stack setSelectionChanged:^{
        [weakSelf updateButtons];
    }];
    [_stack setShow:^(PrintedPage *page) {
        [weakSelf show:page];
    }];
    [_stack setContextMenu:^NSMenu * {
        return [weakSelf pageMenu];
    }];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSZeroRect];
    [scroll setDocumentView:_stack];
    [scroll setHasVerticalScroller:YES];
    [scroll setDrawsBackground:NO];
    [scroll setPostsFrameChangedNotifications:YES];

    // The sidebar's own glass is clear only while the window is the active
    // one, so there is another over it.
    _glass = [[NSVisualEffectView alloc] initWithFrame:NSZeroRect];
    [_glass setMaterial:NSVisualEffectMaterialSidebar];
    [_glass setBlendingMode:NSVisualEffectBlendingModeBehindWindow];
    [self updateGlass];
    NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
    [center addObserver:self selector:@selector(updateGlass) name:NSApplicationDidBecomeActiveNotification object:nil];
    [center addObserver:self selector:@selector(updateGlass) name:NSApplicationDidResignActiveNotification object:nil];
    [center addObserver:_stack selector:@selector(layOut) name:NSViewFrameDidChangeNotification object:scroll];

    NSView *view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, kSidebarWidth, 620)];
    fill(view, @[_glass, scroll]);
    return view;
}

// Eject Sheet and Remove, at the bottom of the sidebar, over the pages.
- (void)addButtonsTo:(NSSplitViewItem *)sidebar
{
    NSButton *eject = button(@"Eject Sheet", self, @selector(ejectSheet:));
    _remove = button(@"Remove", self, @selector(removePage:));
    [_remove setImage:symbol(@"trash", @"Remove")];
    [_remove setImagePosition:NSImageOnly];
    [_remove setToolTip:localized(@"Remove")];
    [_remove setContentHuggingPriority:NSLayoutPriorityRequired forOrientation:NSLayoutConstraintOrientationHorizontal];
    [eject setContentHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];
    NSStackView *buttons = [NSStackView stackViewWithViews:@[eject, _remove]];
    [buttons setEdgeInsets:NSEdgeInsetsMake(10, 12, 12, 12)];

    if (@available(macOS 26, *)) {
        NSSplitViewItemAccessoryViewController *accessory = [[NSSplitViewItemAccessoryViewController alloc] init];
        [accessory setAutomaticallyAppliesContentInsets:NO];
        [accessory setView:buttons];
        [sidebar addBottomAlignedAccessoryViewController:accessory];
        return;
    }

    // Before macOS 26, on a material that blurs the pages under it.
    NSView *view = [[sidebar viewController] view];
    NSVisualEffectView *bar = [[NSVisualEffectView alloc] initWithFrame:NSZeroRect];
    [bar setMaterial:NSVisualEffectMaterialHeaderView];
    [bar setBlendingMode:NSVisualEffectBlendingModeWithinWindow];
    [bar setTranslatesAutoresizingMaskIntoConstraints:NO];
    [buttons setTranslatesAutoresizingMaskIntoConstraints:NO];
    [bar addSubview:buttons];
    [view addSubview:bar];
    [NSLayoutConstraint activateConstraints:@[
        [[bar leadingAnchor] constraintEqualToAnchor:[view leadingAnchor]],
        [[bar trailingAnchor] constraintEqualToAnchor:[view trailingAnchor]],
        [[bar bottomAnchor] constraintEqualToAnchor:[view bottomAnchor]],
        [[buttons topAnchor] constraintEqualToAnchor:[bar topAnchor]],
        [[buttons bottomAnchor] constraintEqualToAnchor:[bar bottomAnchor]],
        [[buttons leadingAnchor] constraintEqualToAnchor:[bar leadingAnchor]],
        [[buttons trailingAnchor] constraintEqualToAnchor:[bar trailingAnchor]],
    ]];
    [[_stack enclosingScrollView] setAdditionalSafeAreaInsets:NSEdgeInsetsMake(0, 0, [buttons fittingSize].height, 0)];
}

// The printer, or a page in its place. The printer is in a scroll view that
// does not scroll, so that the system draws the toolbar's edge over the
// sheet as it does over a page.
- (NSView *)buildContent
{
    _paper = [[PaperView alloc] initWithMachine:_machine];
    [_paper setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
    _printer = [[NSScrollView alloc] initWithFrame:[_paper frame]];
    [_printer setContentView:[[FixedClipView alloc] initWithFrame:[_paper frame]]];
    [_printer setDocumentView:_paper];
    [_printer setDrawsBackground:NO];
    [_printer setVerticalScrollElasticity:NSScrollElasticityNone];
    [_printer setHorizontalScrollElasticity:NSScrollElasticityNone];

    __weak PrinterWindow *weakSelf = self;
    _viewer = [[PageViewer alloc] initWithPages:^NSArray<PrintedPage *> * {
        PrinterWindow *strongSelf = weakSelf;
        return strongSelf ? [strongSelf->_pages copy] : @[];
    }];
    [_viewer setTurned:^(PrintedPage *page) {
        [weakSelf selectAndShow:page];
    }];
    [[_viewer view] setHidden:YES];

    NSView *view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 560, 620)];
    fill(view, @[_printer, [_viewer view]]);
    return view;
}

// ---- The toolbar: the controls of the page shown, and over the sidebar the
// pages' order and Export.

- (NSArray<NSToolbarItemIdentifier> *)toolbarDefaultItemIdentifiers:(NSToolbar *)toolbar
{
    NSMutableArray *identifiers = [NSMutableArray array];

    for (NSToolbarItem *item in [_viewer items]) {
        [identifiers addObject:[item itemIdentifier]];
    }

    [identifiers addObjectsFromArray:@[
        NSToolbarInspectorTrackingSeparatorItemIdentifier, [_order itemIdentifier], NSToolbarFlexibleSpaceItemIdentifier, [_export itemIdentifier]
    ]];
    return identifiers;
}

- (NSArray<NSToolbarItemIdentifier> *)toolbarAllowedItemIdentifiers:(NSToolbar *)toolbar
{
    return [self toolbarDefaultItemIdentifiers:toolbar];
}

- (NSToolbarItem *)toolbar:(NSToolbar *)toolbar itemForItemIdentifier:(NSToolbarItemIdentifier)identifier willBeInsertedIntoToolbar:(BOOL)flag
{
    for (NSToolbarItem *item in [[_viewer items] arrayByAddingObjectsFromArray:@[_order, _export]]) {
        if ([[item itemIdentifier] isEqualToString:identifier]) {
            return item;
        }
    }

    return nil;
}

// The glass is clear while the app is active, not only while the window is:
// the emulator window is the active one while the printer prints.
- (void)updateGlass
{
    [_glass setState:[NSApp isActive] ? NSVisualEffectStateActive : NSVisualEffectStateInactive];
}

// In the order printed, or the newest first.
- (void)showPages
{
    [_stack setPages:settingBool(kSettingPrinterNewestFirst) ? [[_pages reverseObjectEnumerator] allObjects] : _pages];
    [_viewer pagesChanged];
    [self updateTitle];
}

// The other order: the list keeps the page shown in view, or goes back to
// its top.
- (void)orderChanged:(NSMenuItem *)sender
{
    setSetting(kSettingPrinterNewestFirst, @([sender tag] == 1));
    [self showPages];

    if (_shown) {
        [_stack scrollToPage:_shown];
    } else {
        scrollToTop([_stack enclosingScrollView]);
    }
}

- (BOOL)validateMenuItem:(NSMenuItem *)item
{
    if ([item action] == @selector(orderChanged:)) {
        [item setState:([item tag] == 1) == settingBool(kSettingPrinterNewestFirst) ? NSControlStateValueOn : NSControlStateValueOff];
    }

    return YES;
}

// Which page is shown, under the window's title.
- (void)updateTitle
{
    [_window setSubtitle:_shown ? [NSString stringWithFormat:localized(@"Page %ld of %ld"), (long)[_shown number], (long)[_pages count]] : @""];
}

// Shows a page in the printer's place, or with nil the printer. A page
// shown has the keyboard, and the window is drawn as the active one; showing
// the printer gives it back to the emulator window.
- (void)show:(PrintedPage *)page
{
    _shown = page;
    [_stack setShown:page];
    [_printer setHidden:page != nil];
    [[_viewer view] setHidden:page == nil];
    [_viewer showPage:page];
    [self updateTitle];

    if (page) {
        [_viewer takeKeyboard];
    } else {
        [_paper setNeedsDisplay:YES];

        if ([_window isKeyWindow]) {
            [[NSApp mainWindow] makeKeyWindow];
        }
    }
}

// Selects a page alone and shows it, or with nil the printer.
- (void)selectAndShow:(PrintedPage *)page
{
    [_stack setSelection:page ? [NSSet setWithObject:page] : [NSSet set]];
    [self show:page];
    [self updateButtons];
}

// The pages selected, in the order printed.
- (NSArray<PrintedPage *> *)selectedPages
{
    NSSet *selection = [_stack selection];
    return [_pages filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(PrintedPage *page, NSDictionary *bindings) {
                       return [selection containsObject:page];
                   }]];
}

- (void)updateButtons
{
    BOOL selected = [[_stack selection] count] > 0;
    [_export setEnabled:[_pages count] > 0];
    [_remove setEnabled:selected];
    [_export setLabel:localized(selected ? @"Export…" : @"Export All…")];
    [_export setToolTip:[_export label]];
}

- (NSMenu *)pageMenu
{
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@""];
    [menu addItemWithTitle:localized(@"Export…") action:@selector(exportPages:) keyEquivalent:@""];
    [menu addItem:[NSMenuItem separatorItem]];
    [menu addItemWithTitle:localized(@"Remove") action:@selector(removePage:) keyEquivalent:@""];

    for (NSMenuItem *item in [menu itemArray]) {
        [item setTarget:self];
    }

    return menu;
}

// Shows the printer, the sheet going out and a new one in.
- (void)ejectSheet:(id)sender
{
    juku_printer_eject(_machine);
    [self collect];
    [self selectAndShow:nil];
}

// When the page shown is removed, the one printed after it, or the last,
// takes its place, or with none left the printer.
- (void)removePage:(id)sender
{
    NSArray<PrintedPage *> *selected = [self selectedPages];

    if ([selected count] == 0) {
        return;
    }

    PrintedPage *shown = _shown;

    if (shown && [selected containsObject:shown]) {
        shown = nil;

        for (PrintedPage *page in _pages) {
            if (![selected containsObject:page]) {
                shown = page;

                if ([page number] > [_shown number]) {
                    break;
                }
            }
        }
    }

    [_pages removeObjectsInArray:selected];
    [_pages enumerateObjectsUsingBlock:^(PrintedPage *page, NSUInteger i, BOOL *stop) {
        [page setNumber:(NSInteger)i + 1];
    }];
    [self showPages];
    [self selectAndShow:shown];
}

// The selected pages, or with none selected all of them, in the order
// printed, as one PDF, or as PNG pictures: one for a page, numbered files
// for more.
- (void)exportPages:(id)sender
{
    NSArray<PrintedPage *> *selected = [self selectedPages];
    NSArray<PrintedPage *> *pages = [selected count] > 0 ? selected : [_pages copy];

    if ([pages count] == 0) {
        return;
    }

    NSSavePanel *panel = [NSSavePanel savePanel];
    NSPopUpButton *format = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [format addItemsWithTitles:@[@"PDF", localized(@"PNG, 300 dpi")]];
    [format sizeToFit];
    NSTextField *label = [NSTextField labelWithString:localized(@"Format:")];
    NSStackView *accessory = [NSStackView stackViewWithViews:@[label, format]];
    [accessory setEdgeInsets:NSEdgeInsetsMake(10, 10, 10, 10)];
    [panel setAccessoryView:accessory];
    [panel setAllowedContentTypes:@[UTTypePDF]];
    [format setTarget:self];
    [format setAction:@selector(formatChanged:)];
    objc_setAssociatedObject(format, "panel", panel, OBJC_ASSOCIATION_ASSIGN);
    NSString *name =
        [pages count] == 1 ? [NSString stringWithFormat:localized(@"Page %ld"), (long)[pages[0] number]] : localized(@"Printout");
    [panel setNameFieldStringValue:name];

    [panel beginSheetModalForWindow:_window completionHandler:^(NSModalResponse response) {
        if (response != NSModalResponseOK) {
            return;
        }

        BOOL written = [format indexOfSelectedItem] == 0 ? [self writePDF:pages to:[panel URL]] : [self writePNG:pages to:[panel URL]];

        if (!written) {
            NSAlert *alert = [[NSAlert alloc] init];
            [alert setMessageText:[NSString stringWithFormat:localized(@"The pages could not be saved as “%@”."), [[panel URL] lastPathComponent]]];
            [alert beginSheetModalForWindow:self->_window completionHandler:nil];
        }
    }];
}

- (void)formatChanged:(NSPopUpButton *)format
{
    NSSavePanel *panel = objc_getAssociatedObject(format, "panel");
    [panel setAllowedContentTypes:@[[format indexOfSelectedItem] == 0 ? UTTypePDF : UTTypePNG]];
}

- (BOOL)writePDF:(NSArray<PrintedPage *> *)pages to:(NSURL *)url
{
    NSUInteger count = [pages count];
    const JukuSheet **sheets = calloc(count, sizeof *sheets);

    for (NSUInteger i = 0; i < count; i++) {
        sheets[i] = [pages[i] sheet];
    }

    size_t len = 0;
    uint8_t *bytes = juku_sheets_pdf(sheets, count, &len);
    free(sheets);
    BOOL written = [[NSData dataWithBytesNoCopy:bytes length:len freeWhenDone:NO] writeToURL:url options:NSDataWritingAtomic error:nil];
    juku_bytes_free(bytes, len);
    return written;
}

- (BOOL)writePNG:(NSArray<PrintedPage *> *)pages to:(NSURL *)url
{
    NSURL *base = [url URLByDeletingPathExtension];

    for (PrintedPage *page in pages) {
        NSURL *file = url;

        if ([pages count] > 1) {
            NSString *name = [NSString stringWithFormat:@"%@-%ld", [base lastPathComponent], (long)[page number]];
            file = [[[base URLByDeletingLastPathComponent] URLByAppendingPathComponent:name] URLByAppendingPathExtension:@"png"];
        }

        size_t len = 0;
        uint8_t *bytes = juku_sheet_png([page sheet], 300, &len);
        BOOL written = [[NSData dataWithBytesNoCopy:bytes length:len freeWhenDone:NO] writeToURL:file options:NSDataWritingAtomic error:nil];
        juku_bytes_free(bytes, len);

        if (!written) {
            return NO;
        }
    }

    return YES;
}

@end
