#pragma once

#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

#import "Core.m"
#import "KeyboardView.m"
#import "Settings.m"
#import "Strings.m"

// Window → Printer (spec §6.10): the sheet in the emulated Epson FX-800
// coming out of it as it is printed, with the head over the line, and on
// the right the pages printed, which can be shown in the printer's place,
// exported as PDF or PNG, and removed. The printing itself, and the pictures and files, are the core's
// (core/src/printer/).

// The sheet's units: 1/1440" across, 1/432" down.
static const double kSheetX = 1440, kSheetY = 432;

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
    // it changes only with the size, and replaying it, the paper
    // separator's ribs with their gradients, takes longer than the rest.
    CGImageRef _behind;
    NSSize _behindSize;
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
// again only when the size changes, in the window's color space.
- (CGImageRef)behindLayer:(const JukuPrinterScene *)scene
{
    CGFloat backing = [[self window] backingScaleFactor] ?: 1;
    NSSize size = NSMakeSize(ceil(NSWidth([self bounds]) * backing), ceil(NSHeight([self bounds]) * backing));

    if (_behind && NSEqualSizes(size, _behindSize)) {
        return _behind;
    }

    CGImageRelease(_behind);
    _behind = NULL;
    _behindSize = size;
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

// The pages printed, as small pictures in a column that scrolls, under the
// printer's tile (PrinterTileView). A click on a page shows it in the
// printer's place.
@interface PageStackView: NSView
@property(nonatomic, copy) NSArray<PrintedPage *> *pages;
@property(nonatomic, copy) NSSet<PrintedPage *> *selection;
// The page shown, or nil for the printer.
@property(nonatomic, strong) PrintedPage *shown;
@property(nonatomic, copy) void (^selectionChanged)(void);
@property(nonatomic, copy) void (^show)(PrintedPage *page);
@property(nonatomic, copy) NSMenu * (^contextMenu)(void);
// Scrolls the column so that a page, with its number, is in view.
- (void)scrollToPage:(PrintedPage *)page;
@end

@implementation PageStackView {
    // Where a Shift-click's range starts: the page last clicked.
    PrintedPage *_anchor;
}

static const CGFloat kThumbHeight = 150, kThumbGap = 14, kLabel = 18, kPrinterHeight = 64;

- (BOOL)isFlipped
{
    return YES;
}

- (CGFloat)thumbWidth
{
    return round(kThumbHeight * 210 / 297);
}

// Where the pages start, with room above for the first one's selection.
- (CGFloat)pagesTop
{
    return 8;
}

- (void)setPages:(NSArray<PrintedPage *> *)pages
{
    _pages = [pages copy];
    // Pages removed are not selected.
    NSMutableSet *kept = [_selection mutableCopy];
    [kept intersectSet:[NSSet setWithArray:_pages]];
    _selection = [kept copy] ?: [NSSet set];
    NSInteger count = (NSInteger)[_pages count];
    CGFloat height = [self pagesTop] + count * (kThumbHeight + kLabel + kThumbGap);
    NSSize clip = [[self superview] bounds].size;
    [self setFrameSize:NSMakeSize(clip.width, MAX(height, clip.height))];
    [self setNeedsDisplay:YES];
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

- (NSRect)rectForIndex:(NSInteger)i
{
    return NSMakeRect(round((NSWidth([self bounds]) - [self thumbWidth]) / 2), [self pagesTop] + i * (kThumbHeight + kLabel + kThumbGap),
                      [self thumbWidth], kThumbHeight);
}

- (void)scrollToPage:(PrintedPage *)page
{
    NSUInteger i = [_pages indexOfObject:page];

    if (i != NSNotFound) {
        NSRect rect = NSInsetRect([self rectForIndex:(NSInteger)i], 0, -4);
        rect.size.height += kLabel;
        [self scrollRectToVisible:rect];
    }
}

- (NSInteger)indexAt:(NSPoint)point
{
    for (NSInteger i = 0; i < (NSInteger)[_pages count]; i++) {
        if (NSPointInRect(point, NSInsetRect([self rectForIndex:i], -4, -4))) {
            return i;
        }
    }

    return -1;
}

static void drawPageLabel(NSString *text, NSRect under)
{
    NSDictionary *label = @{
        NSFontAttributeName: [NSFont systemFontOfSize:[NSFont smallSystemFontSize]],
        NSForegroundColorAttributeName: [NSColor secondaryLabelColor],
    };
    NSSize size = [text sizeWithAttributes:label];
    [text drawAtPoint:NSMakePoint(round(NSMidX(under) - size.width / 2), NSMaxY(under) + 4) withAttributes:label];
}

static void drawPageSelected(NSRect rect)
{
    [[NSColor selectedContentBackgroundColor] setFill];
    [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(rect, -4, -4) xRadius:4 yRadius:4] fill];
}

- (void)drawRect:(NSRect)dirtyRect
{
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

        if (!NSIntersectsRect(NSInsetRect(rect, -6, -6 - kLabel), dirtyRect)) {
            continue;
        }

        if ([_selection containsObject:_pages[i]]) {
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
        drawPageLabel([NSString stringWithFormat:localized(@"Page %ld"), (long)[_pages[i] number]], rect);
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
    NSInteger i = [self indexAt:[self convertPoint:[event locationInWindow] fromView:nil]];

    if (i < 0) {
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

// The printer's tile at the top of the column, which stays in place as the
// pages scroll: the printer's symbol, on the selection color while the
// printer is shown. A click on it shows the printer.
@interface PrinterTileView: NSView
@property(nonatomic) BOOL selected;
@property(nonatomic, copy) void (^clicked)(void);
+ (CGFloat)height;
@end

@implementation PrinterTileView

// Its height: the tile with a gap above it and its label under it.
+ (CGFloat)height
{
    return kThumbGap + kPrinterHeight + kLabel;
}

- (BOOL)isFlipped
{
    return YES;
}

- (void)setSelected:(BOOL)selected
{
    _selected = selected;
    [self setNeedsDisplay:YES];
}

- (NSRect)tileRect
{
    CGFloat width = round(kThumbHeight * 210 / 297);
    return NSMakeRect(round((NSWidth([self bounds]) - width) / 2), kThumbGap, width, kPrinterHeight);
}

- (void)drawRect:(NSRect)dirtyRect
{
    NSRect printer = [self tileRect];

    if (_selected) {
        drawPageSelected(printer);
    }

    [[NSColor colorWithWhite:0.5 alpha:0.2] setFill];
    [[NSBezierPath bezierPathWithRoundedRect:printer xRadius:4 yRadius:4] fill];
    NSImageSymbolConfiguration *config = [[NSImageSymbolConfiguration configurationWithPointSize:28 weight:NSFontWeightRegular]
        configurationByApplyingConfiguration:[NSImageSymbolConfiguration configurationWithHierarchicalColor:[NSColor labelColor]]];
    NSImage *symbol = [[NSImage imageWithSystemSymbolName:@"printer" accessibilityDescription:localized(@"Printer")] imageWithSymbolConfiguration:config];
    NSSize size = [symbol size];
    [symbol drawInRect:NSMakeRect(round(NSMidX(printer) - size.width / 2), round(NSMidY(printer) - size.height / 2), size.width, size.height)
              fromRect:NSZeroRect
             operation:NSCompositingOperationSourceOver
              fraction:1
        respectFlipped:YES
                 hints:nil];
    drawPageLabel(localized(@"Printer"), printer);
}

- (void)mouseDown:(NSEvent *)event
{
    NSPoint point = [self convertPoint:[event locationInWindow] fromView:nil];

    if (NSPointInRect(point, NSInsetRect([self tileRect], -4, -4)) && _clicked) {
        _clicked();
    }
}

@end

// The page in the viewer: the sheet, with a margin of the viewer's grey
// round it, at the size of the paper in points. A click on it gives the
// window the keyboard, for the arrow keys, which turn the pages, and
// Command-+ and Command-−, which zoom.
@interface PageCanvas: NSView
@property(nonatomic, strong) NSImage *image;
@property(nonatomic, copy) void (^turn)(NSInteger by);
@property(nonatomic, copy) void (^zoom)(CGFloat by);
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

- (void)keyDown:(NSEvent *)event
{
    NSString *keys = [event charactersIgnoringModifiers];
    unichar key = [keys length] > 0 ? [keys characterAtIndex:0] : 0;

    if (key == NSLeftArrowFunctionKey && _turn) {
        _turn(-1);
    } else if (key == NSRightArrowFunctionKey && _turn) {
        _turn(1);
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

// Keeps the page in the middle of the view while it is smaller than it.
@interface CenteringClipView: NSClipView
@end

@implementation CenteringClipView

- (NSRect)constrainBoundsRect:(NSRect)proposedBounds
{
    NSRect bounds = [super constrainBoundsRect:proposedBounds];
    NSRect document = [[self documentView] frame];

    if (NSWidth(bounds) > NSWidth(document)) {
        bounds.origin.x = round((NSWidth(document) - NSWidth(bounds)) / 2);
    }

    if (NSHeight(bounds) > NSHeight(document)) {
        bounds.origin.y = round((NSHeight(document) - NSHeight(bounds)) / 2);
    }

    return bounds;
}

@end

typedef NS_ENUM(NSInteger, PageFit) {
    PageFitWidth,
    PageFitPage,
    PageFitNone,     // zoomed by hand
};

// A printed page, large, in the printer's place: a bar above it turns the
// pages and zooms, to the page's width (as it is first shown), to the whole
// page, or in and out; pinching zooms too.
@interface PageViewer: NSObject
// `pages` gives the pages in the order printed.
- (instancetype)initWithPages:(NSArray<PrintedPage *> * (^)(void))pages;
@property(nonatomic, readonly) NSView *view;
// Asks for another page to be shown, by Previous or Next.
@property(nonatomic, copy) void (^turned)(PrintedPage *page);
- (void)showPage:(PrintedPage *)page;
// After pages were printed or removed.
- (void)pagesChanged;
@end

@implementation PageViewer {
    NSArray<PrintedPage *> * (^_pages)(void);
    NSScrollView *_scroll;
    PageCanvas *_canvas;
    PrintedPage *_page;
    PageFit _fit;
    NSSegmentedControl *_turn;
    NSSegmentedControl *_zoom;
    NSSegmentedControl *_fitControl;
    NSTextField *_label;
}

// 200 dpi: the dots are round on a Retina screen up to about 1.4×.
static const uint32_t kViewerDpi = 200;

static NSImage *symbol(NSString *name, NSString *description)
{
    return [NSImage imageWithSystemSymbolName:name accessibilityDescription:localized(description)];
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
        _scroll = [[NSScrollView alloc] initWithFrame:NSZeroRect];
        [_scroll setContentView:[[CenteringClipView alloc] initWithFrame:NSZeroRect]];
        [_scroll setDocumentView:_canvas];
        [_scroll setHasVerticalScroller:YES];
        [_scroll setHasHorizontalScroller:YES];
        [_scroll setAutohidesScrollers:YES];
        [_scroll setAllowsMagnification:YES];
        [_scroll setMinMagnification:0.25];
        [_scroll setMaxMagnification:6];
        [_scroll setBackgroundColor:[NSColor colorWithWhite:0.3 alpha:1]];
        [_scroll setTranslatesAutoresizingMaskIntoConstraints:NO];
        [_scroll setPostsFrameChangedNotifications:YES];
        NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
        [center addObserver:self selector:@selector(magnified:) name:NSScrollViewDidEndLiveMagnifyNotification object:_scroll];
        [center addObserver:self selector:@selector(resized:) name:NSViewFrameDidChangeNotification object:_scroll];

        _turn = [NSSegmentedControl segmentedControlWithImages:@[symbol(@"chevron.left", @"Previous Page"), symbol(@"chevron.right", @"Next Page")]
                                                  trackingMode:NSSegmentSwitchTrackingMomentary
                                                        target:self
                                                        action:@selector(turnClicked:)];
        [_turn setToolTip:localized(@"Previous Page") forSegment:0];
        [_turn setToolTip:localized(@"Next Page") forSegment:1];
        _label = [NSTextField labelWithString:@""];
        [_label setTextColor:[NSColor secondaryLabelColor]];
        _zoom = [NSSegmentedControl segmentedControlWithImages:@[symbol(@"minus.magnifyingglass", @"Zoom Out"), symbol(@"plus.magnifyingglass", @"Zoom In")]
                                                  trackingMode:NSSegmentSwitchTrackingMomentary
                                                        target:self
                                                        action:@selector(zoomClicked:)];
        [_zoom setToolTip:localized(@"Zoom Out") forSegment:0];
        [_zoom setToolTip:localized(@"Zoom In") forSegment:1];
        _fitControl = [NSSegmentedControl segmentedControlWithLabels:@[localized(@"Fit Page"), localized(@"Fit Width")]
                                                        trackingMode:NSSegmentSwitchTrackingSelectOne
                                                              target:self
                                                              action:@selector(fitClicked:)];

        NSStackView *bar = [[NSStackView alloc] initWithFrame:NSZeroRect];
        [bar addView:_turn inGravity:NSStackViewGravityLeading];
        [bar addView:_label inGravity:NSStackViewGravityLeading];
        [bar addView:_zoom inGravity:NSStackViewGravityTrailing];
        [bar addView:_fitControl inGravity:NSStackViewGravityTrailing];
        [bar setSpacing:10];
        [bar setEdgeInsets:NSEdgeInsetsMake(8, 12, 8, 12)];
        [bar setTranslatesAutoresizingMaskIntoConstraints:NO];
        NSBox *line = [[NSBox alloc] initWithFrame:NSMakeRect(0, 0, 100, 1)];
        [line setBoxType:NSBoxSeparator];
        [line setTranslatesAutoresizingMaskIntoConstraints:NO];

        _view = [[NSView alloc] initWithFrame:NSZeroRect];
        [_view addSubview:bar];
        [_view addSubview:line];
        [_view addSubview:_scroll];
        [NSLayoutConstraint activateConstraints:@[
            [[bar topAnchor] constraintEqualToAnchor:[_view topAnchor]],
            [[bar leadingAnchor] constraintEqualToAnchor:[_view leadingAnchor]],
            [[bar trailingAnchor] constraintEqualToAnchor:[_view trailingAnchor]],
            [[line topAnchor] constraintEqualToAnchor:[bar bottomAnchor]],
            [[line leadingAnchor] constraintEqualToAnchor:[_view leadingAnchor]],
            [[line trailingAnchor] constraintEqualToAnchor:[_view trailingAnchor]],
            [[line heightAnchor] constraintEqualToConstant:1],
            [[_scroll topAnchor] constraintEqualToAnchor:[line bottomAnchor]],
            [[_scroll leadingAnchor] constraintEqualToAnchor:[_view leadingAnchor]],
            [[_scroll trailingAnchor] constraintEqualToAnchor:[_view trailingAnchor]],
            [[_scroll bottomAnchor] constraintEqualToAnchor:[_view bottomAnchor]],
        ]];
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
    [_turn setEnabled:i != NSNotFound && i > 0 forSegment:0];
    [_turn setEnabled:i != NSNotFound && i + 1 < [pages count] forSegment:1];
    [_label setStringValue:i != NSNotFound ? [NSString stringWithFormat:localized(@"Page %ld of %ld"), (long)i + 1, (long)[pages count]] : @""];
    [_fitControl setSelected:_fit == PageFitPage forSegment:0];
    [_fitControl setSelected:_fit == PageFitWidth forSegment:1];
}

- (void)turnClicked:(NSSegmentedControl *)sender
{
    [self turnBy:[sender selectedSegment] == 0 ? -1 : 1];
}

- (void)zoomClicked:(NSSegmentedControl *)sender
{
    [self zoomBy:[sender selectedSegment] == 0 ? 0.8 : 1.25];
}

- (void)fitClicked:(NSSegmentedControl *)sender
{
    _fit = [sender selectedSegment] == 0 ? PageFitPage : PageFitWidth;
    [self fitKeepingTop:NO];
    [self updateControls];
}

// ---- Pages

- (void)showPage:(PrintedPage *)page
{
    if (page != _page) {
        _page = page;
        [_canvas setImage:[page imageAtDpi:kViewerDpi]];
        [_view layoutSubtreeIfNeeded];
        [self fitKeepingTop:NO];
        [_canvas scrollPoint:NSZeroPoint];
    }

    [self updateControls];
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

    NSSize view = [_scroll contentSize];
    NSSize page = [_canvas frame].size;
    CGFloat across = view.width / page.width;
    CGFloat magnification = _fit == PageFitWidth ? across : MIN(across, view.height / page.height);
    NSRect visible = [_scroll documentVisibleRect];
    [_scroll setMagnification:magnification];

    if (keepTop) {
        [_canvas scrollPoint:NSMakePoint(0, NSMinY(visible))];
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

@interface PrinterWindow: NSObject<NSWindowDelegate>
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

// The column of pages on the right.
static const CGFloat kSidebarWidth = 210;

@implementation PrinterWindow {
    JukuMachine *_machine;
    NSPanel *_window;
    PaperView *_paper;
    PrinterTileView *_tile;
    PageStackView *_stack;
    NSPopUpButton *_order;
    NSButton *_export;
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
    [b setControlSize:NSControlSizeRegular];
    return b;
}

- (void)build
{
    _paper = [[PaperView alloc] initWithMachine:_machine];
    [_paper setTranslatesAutoresizingMaskIntoConstraints:NO];

    __weak PrinterWindow *weakSelf = self;
    _tile = [[PrinterTileView alloc] initWithFrame:NSZeroRect];
    [_tile setTranslatesAutoresizingMaskIntoConstraints:NO];
    [_tile setSelected:YES];
    [_tile setClicked:^{
        [weakSelf selectAndShow:nil];
    }];

    // Over the pages, their order: the first printed at the top, or the
    // last.
    NSTextField *pagesLabel = [NSTextField labelWithString:localized(@"Pages")];
    [pagesLabel setFont:[NSFont boldSystemFontOfSize:[NSFont smallSystemFontSize]]];
    [pagesLabel setTextColor:[NSColor secondaryLabelColor]];
    _order = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    [_order addItemsWithTitles:@[localized(@"Oldest First"), localized(@"Newest First")]];
    [_order setControlSize:NSControlSizeSmall];
    [_order setFont:[NSFont systemFontOfSize:[NSFont smallSystemFontSize]]];
    [_order setBordered:NO];
    [_order selectItemAtIndex:settingBool(kSettingPrinterNewestFirst) ? 1 : 0];
    [_order setTarget:self];
    [_order setAction:@selector(orderChanged:)];
    NSStackView *orderRow = [NSStackView stackViewWithViews:@[pagesLabel, _order]];
    [orderRow setDistribution:NSStackViewDistributionEqualCentering];
    [orderRow setEdgeInsets:NSEdgeInsetsMake(0, 14, 0, 8)];
    [orderRow setTranslatesAutoresizingMaskIntoConstraints:NO];
    // A line under it, over the pages as they scroll.
    NSBox *pagesLine = [[NSBox alloc] initWithFrame:NSMakeRect(0, 0, 100, 1)];
    [pagesLine setBoxType:NSBoxSeparator];
    [pagesLine setTranslatesAutoresizingMaskIntoConstraints:NO];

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
    [scroll setTranslatesAutoresizingMaskIntoConstraints:NO];

    // The pages are a column on the right, with the buttons under them, so
    // the printer has the window's height.
    NSButton *eject = button(@"Eject Sheet", self, @selector(ejectSheet:));
    _export = button(@"Export…", self, @selector(exportPages:));
    _remove = button(@"Remove", self, @selector(removePage:));
    NSStackView *pageButtons = [NSStackView stackViewWithViews:@[_remove, _export]];
    [pageButtons setDistribution:NSStackViewDistributionFillEqually];
    NSStackView *buttons = [NSStackView stackViewWithViews:@[eject, pageButtons]];
    [buttons setOrientation:NSUserInterfaceLayoutOrientationVertical];
    // Eject Sheet as wide as the two buttons under it.
    [[[eject widthAnchor] constraintEqualToAnchor:[pageButtons widthAnchor]] setActive:YES];
    [[[pageButtons widthAnchor] constraintEqualToAnchor:[buttons widthAnchor] constant:-24] setActive:YES];
    [buttons setEdgeInsets:NSEdgeInsetsMake(8, 12, 12, 12)];
    [buttons setTranslatesAutoresizingMaskIntoConstraints:NO];

    // Taller than wide, so that it is a vertical separator: a horizontal
    // one would hold the window to its own height.
    NSBox *separator = [[NSBox alloc] initWithFrame:NSMakeRect(0, 0, 1, 100)];
    [separator setBoxType:NSBoxSeparator];
    [separator setTranslatesAutoresizingMaskIntoConstraints:NO];

    const CGFloat sidebar = kSidebarWidth;
    // A panel that becomes key only for what needs the keyboard (the save
    // panel), so that the emulator window keeps it and typing goes on.
    _window = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 560 + sidebar, 620)
                                         styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable |
                                                   NSWindowStyleMaskMiniaturizable
                                           backing:NSBackingStoreBuffered
                                             defer:YES];
    [_window setBecomesKeyOnlyIfNeeded:YES];
    [_window setFloatingPanel:NO];
    [_window setHidesOnDeactivate:NO];
    [_window setTitle:localized(@"Printer")];
    [_window setReleasedWhenClosed:NO];
    [_window setDelegate:self];
    [_window setContentMinSize:NSMakeSize(300 + sidebar, 400)];

    // A page shown takes the printer's place.
    _viewer = [[PageViewer alloc] initWithPages:^NSArray<PrintedPage *> * {
        PrinterWindow *strongSelf = weakSelf;
        return strongSelf ? [strongSelf->_pages copy] : @[];
    }];
    [_viewer setTurned:^(PrintedPage *page) {
        [weakSelf selectAndShow:page];
    }];
    NSView *pageView = [_viewer view];
    [pageView setTranslatesAutoresizingMaskIntoConstraints:NO];
    [pageView setHidden:YES];

    NSView *content = [_window contentView];
    [content addSubview:_paper];
    [content addSubview:pageView];
    [content addSubview:separator];
    [content addSubview:_tile];
    [content addSubview:orderRow];
    [content addSubview:pagesLine];
    [content addSubview:scroll];
    [content addSubview:buttons];
    [NSLayoutConstraint activateConstraints:@[
        [[_paper topAnchor] constraintEqualToAnchor:[content topAnchor]],
        [[_paper bottomAnchor] constraintEqualToAnchor:[content bottomAnchor]],
        [[_paper leadingAnchor] constraintEqualToAnchor:[content leadingAnchor]],
        [[pageView topAnchor] constraintEqualToAnchor:[content topAnchor]],
        [[pageView bottomAnchor] constraintEqualToAnchor:[content bottomAnchor]],
        [[pageView leadingAnchor] constraintEqualToAnchor:[content leadingAnchor]],
        [[pageView trailingAnchor] constraintEqualToAnchor:[_paper trailingAnchor]],
        [[separator leadingAnchor] constraintEqualToAnchor:[_paper trailingAnchor]],
        [[separator topAnchor] constraintEqualToAnchor:[content topAnchor]],
        [[separator bottomAnchor] constraintEqualToAnchor:[content bottomAnchor]],
        [[separator widthAnchor] constraintEqualToConstant:1],
        [[_tile leadingAnchor] constraintEqualToAnchor:[separator trailingAnchor]],
        [[_tile trailingAnchor] constraintEqualToAnchor:[content trailingAnchor]],
        [[_tile topAnchor] constraintEqualToAnchor:[content topAnchor]],
        [[_tile heightAnchor] constraintEqualToConstant:[PrinterTileView height]],
        [[orderRow leadingAnchor] constraintEqualToAnchor:[separator trailingAnchor]],
        [[orderRow trailingAnchor] constraintEqualToAnchor:[content trailingAnchor]],
        [[orderRow topAnchor] constraintEqualToAnchor:[_tile bottomAnchor] constant:8],
        [[scroll leadingAnchor] constraintEqualToAnchor:[separator trailingAnchor]],
        [[scroll trailingAnchor] constraintEqualToAnchor:[content trailingAnchor]],
        [[pagesLine leadingAnchor] constraintEqualToAnchor:[separator trailingAnchor] constant:12],
        [[pagesLine trailingAnchor] constraintEqualToAnchor:[content trailingAnchor] constant:-12],
        [[pagesLine topAnchor] constraintEqualToAnchor:[orderRow bottomAnchor] constant:4],
        [[scroll topAnchor] constraintEqualToAnchor:[pagesLine bottomAnchor]],
        [[scroll widthAnchor] constraintEqualToConstant:sidebar],
        [[buttons topAnchor] constraintEqualToAnchor:[scroll bottomAnchor]],
        [[buttons leadingAnchor] constraintEqualToAnchor:[scroll leadingAnchor]],
        [[buttons trailingAnchor] constraintEqualToAnchor:[content trailingAnchor]],
        [[buttons bottomAnchor] constraintEqualToAnchor:[content bottomAnchor]],
    ]];
    [content layoutSubtreeIfNeeded];
    [self showPages];
    [self updateButtons];
}

- (void)windowDidResize:(NSNotification *)notification
{
    [self showPages];
}

// In the order printed, or the newest first.
- (void)showPages
{
    [_stack setPages:settingBool(kSettingPrinterNewestFirst) ? [[_pages reverseObjectEnumerator] allObjects] : _pages];
    [_viewer pagesChanged];
}

// The other order: the column keeps the page shown in view, or goes back to
// its top.
- (void)orderChanged:(NSPopUpButton *)sender
{
    setSetting(kSettingPrinterNewestFirst, @([sender indexOfSelectedItem] == 1));
    [self showPages];

    if (_shown) {
        [_stack scrollToPage:_shown];
    } else {
        [_stack scrollPoint:NSZeroPoint];
    }
}

// Shows a page in the printer's place, or with nil the printer. Showing the
// printer gives the keyboard back to the emulator window, if a click on the
// page had taken it.
- (void)show:(PrintedPage *)page
{
    _shown = page;
    [_stack setShown:page];
    [_tile setSelected:page == nil];
    [_paper setHidden:page != nil];
    [[_viewer view] setHidden:page == nil];

    if (page) {
        [_viewer showPage:page];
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
    [_export setTitle:localized(selected ? @"Export…" : @"Export All…")];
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
