#pragma once

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <Metal/Metal.h>
#import <simd/simd.h>

#import "Core.m"
#import "Settings.m"
#import "Strings.m"
#import "../../shared/CRTShared.h"

#define kInFlightFrames 3

// The scene round the picture is drawn into two textures (Shaders.metal,
// fsh_scene): its light, and the points of the opening's wall.
#define kSceneTextures 2
static const MTLPixelFormat kSceneFormats[kSceneTextures] = { MTLPixelFormatRGBA16Float, MTLPixelFormatRG16Unorm };

// The monitor badge's bitmap (core/src/badge.rs): its lettering and emblem,
// the plate's tone at each point, which the scene's pass lights. It is small,
// and mipmapped, so it is a little soft in full screen.
static id<MTLTexture> makeBadgeTexture(id<MTLDevice> device, MTLStorageMode storage)
{
    size_t width, height;
    juku_badge_size(&width, &height);
    NSMutableData *bytes = [NSMutableData dataWithLength:width * height];
    juku_badge_mask([bytes mutableBytes], [bytes length]);
    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm
                                                                                    width:width
                                                                                   height:height
                                                                                mipmapped:YES];
    [desc setUsage:MTLTextureUsageShaderRead];
    [desc setStorageMode:storage];
    id<MTLTexture> texture = [device newTextureWithDescriptor:desc];
    [texture replaceRegion:MTLRegionMake2D(0, 0, width, height) mipmapLevel:0 withBytes:[bytes bytes] bytesPerRow:width];
    [texture setLabel:@"Badge"];
    return texture;
}

@interface Renderer: NSObject

@property(nonatomic, readonly) id<MTLDevice> device;
// Real Size: the drawable's pixels to a millimeter of the screen, for the
// monitor drawn as large as it is, whatever the Zoom setting; 0 for the
// Zoom setting's view.
@property(nonatomic) float realSize;

// Draws `frame`. `elapsed` is the time in seconds the phosphor has had to
// decay since the picture held by the previous draw.
- (void)drawFrame:(const JukuFrame *)frame toDrawable:(id<CAMetalDrawable>)drawable elapsed:(double)elapsed;
// `frame` drawn as a PNG of `width` × `height` pixels, as the window would
// show it with the current settings but with no afterglow. Nil on failure.
- (NSData *)pngForFrame:(const JukuFrame *)frame width:(NSUInteger)width height:(NSUInteger)height;

@end

@implementation Renderer
{
    id<MTLCommandQueue> _commandQueue;
    id<MTLRenderPipelineState> _decodePipeline;
    id<MTLRenderPipelineState> _persistPipeline;
    id<MTLRenderPipelineState> _crtPipeline;
    id<MTLRenderPipelineState> _flatPipeline;
    id<MTLRenderPipelineState> _downsamplePipeline;
    id<MTLTexture> _videoTextures[kInFlightFrames];
    id<MTLTexture> _beam;               // decoded canvas
    id<MTLTexture> _phosphor[2];        // persistence, ping-pong
    id<MTLTexture> _room;               // the room behind the monitor, drawn once for each Room setting
    id<MTLTexture> _badge;              // the monitor badge's bitmap, from the core
    id<MTLRenderPipelineState> _roomPipeline;
    int _roomDrawn;                     // the Room setting _room holds, or -1
    id<MTLRenderPipelineState> _scenePipeline;
    id<MTLTexture> _scene[kSceneTextures];  // the scene round the picture, drawn when it changes
    CRTUniforms _sceneDrawn;            // what _scene was drawn with
    dispatch_semaphore_t _frameSemaphore;
    NSUInteger _frameIndex;
    MTLStorageMode _cpuStorage;         // for textures the CPU writes or reads
}

// A pipeline that draws `fragment` over the whole of a texture of `format`,
// and of a second one of `format1`, if that is not MTLPixelFormatInvalid.
static id<MTLRenderPipelineState> makePipeline(id<MTLDevice> device, id<MTLLibrary> library, NSString *fragment,
                                               MTLPixelFormat format, MTLPixelFormat format1)
{
    MTLRenderPipelineDescriptor *desc = [[MTLRenderPipelineDescriptor alloc] init];
    [desc setLabel:fragment];
    [desc setVertexFunction:[library newFunctionWithName:@"vsh_fullscreen"]];
    [desc setFragmentFunction:[library newFunctionWithName:fragment]];
    [[desc colorAttachments][0] setPixelFormat:format];
    [[desc colorAttachments][1] setPixelFormat:format1];

    NSError *error;
    id<MTLRenderPipelineState> pipeline = [device newRenderPipelineStateWithDescriptor:desc error:&error];

    if (!pipeline) {
        NSLog(@"ERROR: Failed to create pipeline %@: %@", fragment, error);
    }

    return pipeline;
}

// The GPU to draw with. A Mac with two GPUs gets the integrated one, as
// NSSupportsAutomaticGraphicsSwitching in Info.plist says: the default device
// would be the discrete GPU, and using it would switch the whole Mac to it,
// costing battery for a picture this small. Apple silicon has one GPU, which
// is not a low-power one, and takes the default.
static id<MTLDevice> chooseDevice(void)
{
    for (id<MTLDevice> device in MTLCopyAllDevices()) {
        if ([device isLowPower] && ![device isRemovable] && ![device isHeadless]) {
            return device;
        }
    }

    return MTLCreateSystemDefaultDevice();
}

// The phosphor textures have mipmaps: the 3D bezel's wall is lit by wide
// averages of the face (Shaders.metal, faceLight), and the halation is one.
static id<MTLTexture> makeCanvasTexture(id<MTLDevice> device, MTLPixelFormat format, BOOL mipmapped, NSString *label)
{
    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format
                                                                                    width:kCanvasWidth
                                                                                   height:kCanvasHeight
                                                                                mipmapped:mipmapped];
    [desc setUsage:MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget];
    [desc setStorageMode:MTLStorageModePrivate];
    id<MTLTexture> texture = [device newTextureWithDescriptor:desc];
    [texture setLabel:label];
    return texture;
}

// One pass: `pipeline` drawn into `target`, and into `target1` too if the
// pipeline has two targets.
static void encodePass2(id<MTLCommandBuffer> commandBuffer, id<MTLTexture> target, id<MTLTexture> target1, MTLLoadAction load,
                        id<MTLRenderPipelineState> pipeline, const CRTUniforms *uniforms,
                        id<MTLTexture> texture0, id<MTLTexture> texture1, id<MTLTexture> texture2)
{
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    id<MTLTexture> targets[2] = { target, target1 };

    for (NSUInteger i = 0; i < 2 && targets[i]; i++) {
        MTLRenderPassColorAttachmentDescriptor *color = [pass colorAttachments][i];
        [color setTexture:targets[i]];
        [color setLoadAction:load];
        [color setStoreAction:MTLStoreActionStore];
        [color setClearColor:MTLClearColorMake(0.0, 0.0, 0.0, 1.0)];
    }

    id<MTLRenderCommandEncoder> encoder = [commandBuffer renderCommandEncoderWithDescriptor:pass];

    if (pipeline) {     // without one the pass only clears
        [encoder setLabel:[pipeline label]];
        [encoder setRenderPipelineState:pipeline];
        [encoder setFragmentBytes:uniforms length:sizeof(*uniforms) atIndex:0];
        [encoder setFragmentTexture:texture0 atIndex:0];
        [encoder setFragmentTexture:texture1 atIndex:1];
        [encoder setFragmentTexture:texture2 atIndex:2];
        [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    }

    [encoder endEncoding];
}

static void encodePass(id<MTLCommandBuffer> commandBuffer, id<MTLTexture> target, MTLLoadAction load,
                       id<MTLRenderPipelineState> pipeline, const CRTUniforms *uniforms,
                       id<MTLTexture> texture0, id<MTLTexture> texture1, id<MTLTexture> texture2)
{
    encodePass2(commandBuffer, target, nil, load, pipeline, uniforms, texture0, texture1, texture2);
}

// Each mip level of `texture` drawn from the one above it (Shaders.metal,
// fsh_downsample), which it reads through a view of that level alone.
static void encodeMipmaps(id<MTLCommandBuffer> commandBuffer, id<MTLRenderPipelineState> pipeline, id<MTLTexture> texture)
{
    for (NSUInteger level = 1; level < [texture mipmapLevelCount]; level++) {
        id<MTLTexture> above = [texture newTextureViewWithPixelFormat:[texture pixelFormat]
                                                          textureType:MTLTextureType2D
                                                               levels:NSMakeRange(level - 1, 1)
                                                               slices:NSMakeRange(0, 1)];
        MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
        MTLRenderPassColorAttachmentDescriptor *color = [pass colorAttachments][0];
        [color setTexture:texture];
        [color setLevel:level];
        [color setLoadAction:MTLLoadActionDontCare];
        [color setStoreAction:MTLStoreActionStore];

        id<MTLRenderCommandEncoder> encoder = [commandBuffer renderCommandEncoderWithDescriptor:pass];
        [encoder setLabel:[pipeline label]];
        [encoder setRenderPipelineState:pipeline];
        [encoder setFragmentTexture:above atIndex:0];
        [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [encoder endEncoding];
    }
}

- (instancetype)init
{
    self = [super init];

    if (!self) {
        return nil;
    }

    _device = chooseDevice();
    // Apple's GPUs share the Mac's memory with the CPU, so a texture the CPU
    // writes or reads can be shared. Intel's and AMD's GPUs take no shared
    // textures: there it is managed, a copy on each side that Metal keeps in
    // step, and `pngForFrame:` brings its target back with a blit.
    _cpuStorage = [_device supportsFamily:MTLGPUFamilyApple1] ? MTLStorageModeShared : MTLStorageModeManaged;
    _commandQueue = [_device newCommandQueue];
    id<MTLLibrary> library = [_device newDefaultLibrary];

    if (!library) {
        NSLog(@"ERROR: Cannot load the default shader library");
        return nil;
    }

    _decodePipeline = makePipeline(_device, library, @"fsh_decode", MTLPixelFormatR16Float, MTLPixelFormatInvalid);
    _persistPipeline = makePipeline(_device, library, @"fsh_persist", MTLPixelFormatRG16Float, MTLPixelFormatInvalid);
    _crtPipeline = makePipeline(_device, library, @"fsh_crt", MTLPixelFormatBGRA8Unorm_sRGB, MTLPixelFormatInvalid);
    _flatPipeline = makePipeline(_device, library, @"fsh_flat", MTLPixelFormatBGRA8Unorm_sRGB, MTLPixelFormatInvalid);
    _downsamplePipeline = makePipeline(_device, library, @"fsh_downsample", MTLPixelFormatRG16Float, MTLPixelFormatInvalid);
    _roomPipeline = makePipeline(_device, library, @"fsh_room", MTLPixelFormatRGBA16Float, MTLPixelFormatInvalid);
    _scenePipeline = makePipeline(_device, library, @"fsh_scene", kSceneFormats[0], kSceneFormats[1]);

    if (!_decodePipeline || !_persistPipeline || !_crtPipeline || !_flatPipeline || !_downsamplePipeline || !_roomPipeline
        || !_scenePipeline) {
        return nil;
    }

    MTLTextureDescriptor *videoDesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Uint
                                                                                         width:JukuRasterBytes
                                                                                        height:JukuRasterLines
                                                                                     mipmapped:NO];
    [videoDesc setUsage:MTLTextureUsageShaderRead];
    [videoDesc setStorageMode:_cpuStorage];

    for (int i = 0; i < kInFlightFrames; i++) {
        _videoTextures[i] = [_device newTextureWithDescriptor:videoDesc];
        [_videoTextures[i] setLabel:[NSString stringWithFormat:@"Video RAM %d", i]];
    }

    _beam = makeCanvasTexture(_device, MTLPixelFormatR16Float, NO, @"Beam");
    _phosphor[0] = makeCanvasTexture(_device, MTLPixelFormatRG16Float, YES, @"Phosphor 0");
    _phosphor[1] = makeCanvasTexture(_device, MTLPixelFormatRG16Float, YES, @"Phosphor 1");
    MTLTextureDescriptor *roomDesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA16Float
                                                                                        width:kRoomTextureWidth
                                                                                       height:kRoomTextureHeight
                                                                                    mipmapped:NO];
    [roomDesc setUsage:MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget];
    [roomDesc setStorageMode:MTLStorageModePrivate];
    _room = [_device newTextureWithDescriptor:roomDesc];
    [_room setLabel:@"Room"];
    _badge = makeBadgeTexture(_device, _cpuStorage);
    _frameSemaphore = dispatch_semaphore_create(kInFlightFrames);

    // Start the phosphor dark, and draw the room.
    id<MTLCommandBuffer> setup = [_commandQueue commandBuffer];
    for (int i = 0; i < 2; i++) {
        encodePass(setup, _phosphor[i], MTLLoadActionClear, nil, NULL, nil, nil, nil);
    }

    _roomDrawn = -1;
    [self encodeRoom:setup];
    id<MTLBlitCommandEncoder> blit = [setup blitCommandEncoder];
    [blit generateMipmapsForTexture:_badge];
    [blit endEncoding];
    [setup commit];
    return self;
}

// The Room setting, kRoomHome or kRoomSchool.
static int environment(void)
{
    return (int)MIN(MAX(settingInteger(kSettingEnvironment), 0), kRoomCount - 1);
}

// Draws the room into _room, before what `commandBuffer` draws next, if the
// Room setting has changed since it was drawn. It does not change otherwise:
// the scene's pass scales it by the room light, and is drawn after it.
- (void)encodeRoom:(id<MTLCommandBuffer>)commandBuffer
{
    int room = environment();

    if (room != _roomDrawn) {
        encodePass(commandBuffer, _room, MTLLoadActionDontCare, _roomPipeline,
                   &(CRTUniforms){ .environment = (unsigned int)room }, nil, nil, nil);
        _roomDrawn = room;
    }
}

// The scene's two textures, for a drawable of `uniforms`' size.
- (BOOL)makeScene:(id<MTLTexture> __strong [kSceneTextures])scene for:(const CRTUniforms *)uniforms
{
    for (int i = 0; i < kSceneTextures; i++) {
        MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:kSceneFormats[i]
                                                                                        width:(NSUInteger)uniforms->output.x
                                                                                       height:(NSUInteger)uniforms->output.y
                                                                                    mipmapped:NO];
        [desc setUsage:MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget];
        [desc setStorageMode:MTLStorageModePrivate];
        scene[i] = [_device newTextureWithDescriptor:desc];
        [scene[i] setLabel:i == 0 ? @"Scene" : @"Scene wall"];
    }

    return scene[0] && scene[1];
}

// Draws the scene for `uniforms` into _scene, before what `commandBuffer`
// draws next, if it is not what _scene holds. Frames still in flight read
// _scene before this pass writes it, as the queue runs them in order, and
// keep the textures a drawable of another size has replaced.
- (BOOL)encodeScene:(id<MTLCommandBuffer>)commandBuffer uniforms:(const CRTUniforms *)uniforms
{
    if (_scene[0] && !juku_crt_scene_changed(uniforms, &_sceneDrawn)) {
        return YES;
    }

    if (!_scene[0] || !simd_equal(uniforms->output, _sceneDrawn.output)) {
        if (![self makeScene:_scene for:uniforms]) {
            _scene[0] = _scene[1] = nil;
            return NO;
        }
    }

    [self encodeRoom:commandBuffer];
    encodePass2(commandBuffer, _scene[0], _scene[1], MTLLoadActionDontCare, _scenePipeline, uniforms, _room, _badge, nil);
    _sceneDrawn = *uniforms;
    return YES;
}

// The Zoom setting, 0 to kZoomLevels − 1.
static int zoomLevel(void)
{
    return (int)MIN(MAX(settingInteger(kSettingZoom), 0), kZoomLevels - 1);
}

// Their names, in the order of the setting's values (core/src/crt.rs,
// ZOOM_MARGINS).
static NSArray<NSString *> *zoomTitles(void)
{
    return @[localized(@"Tube Only"), localized(@"Screen"), localized(@"Screen and Bezel"), localized(@"Screen and Badge"),
             localized(@"Whole Monitor")];
}

// The room left around the tube with the current settings: Zoom's, or none
// with CRT Effects off, which draws the picture alone.
static TubeMargins tubeMargins(void)
{
    return juku_crt_margins((uint32_t)zoomLevel(), settingBool(kSettingCRTEffects));
}

// The uniforms for a draw into `target` (core/src/crt.rs), `elapsed`
// seconds after the last. `thumbnail`: the view of a snapshot's thumbnail
// (kZoomThumbnail), never Real Size.
- (CRTUniforms)uniformsForTarget:(id<MTLTexture>)target elapsed:(double)elapsed thumbnail:(BOOL)thumbnail
{
    JukuCrtSettings settings = {
        .crtEffects = settingBool(kSettingCRTEffects),
        .brightness = (float)settingDouble(kSettingBrightness),
        .contrast = (float)settingDouble(kSettingContrast),
        .scanlines = (float)settingDouble(kSettingScanlines),
        .glow = (float)settingDouble(kSettingGlow),
        .pincushion = (float)settingDouble(kSettingPincushion),
        .hPosition = (float)settingDouble(kSettingHPosition),
        .vPosition = (float)settingDouble(kSettingVPosition),
        .hSize = (float)settingDouble(kSettingHSize),
        .vSize = (float)settingDouble(kSettingVSize),
        .hLinearity = (float)settingDouble(kSettingHLinearity),
        .vLinearity = (float)settingDouble(kSettingVLinearity),
        .material = (uint32_t)MAX(settingInteger(kSettingMaterial), 0),
        .environment = (uint32_t)environment(),
        .room = (float)settingDouble(kSettingRoom),
        .glassReflections = settingBool(kSettingGlassReflections),
        .zoom = (uint32_t)zoomLevel(),
    };
    CRTUniforms uniforms = { 0 };
    juku_crt_uniforms(&settings, (float)[target width], (float)[target height], elapsed, _realSize, thumbnail, &uniforms);
    return uniforms;
}

- (void)drawFrame:(const JukuFrame *)frame toDrawable:(id<CAMetalDrawable>)drawable elapsed:(double)elapsed
{
    if (!drawable) {
        return;
    }

    dispatch_semaphore_wait(_frameSemaphore, DISPATCH_TIME_FOREVER);

    id<MTLTexture> video = _videoTextures[_frameIndex % kInFlightFrames];
    id<MTLTexture> previous = _phosphor[_frameIndex & 1];
    id<MTLTexture> phosphor = _phosphor[(_frameIndex + 1) & 1];
    _frameIndex++;

    [video replaceRegion:MTLRegionMake2D(0, 0, JukuRasterBytes, JukuRasterLines)
             mipmapLevel:0
               withBytes:frame->data
             bytesPerRow:JukuRasterBytes];

    id<MTLTexture> target = [drawable texture];
    CRTUniforms uniforms = [self uniformsForTarget:target elapsed:elapsed thumbnail:NO];

    id<MTLCommandBuffer> commandBuffer = [_commandQueue commandBuffer];
    dispatch_semaphore_t semaphore = _frameSemaphore;
    [commandBuffer addCompletedHandler:^(id<MTLCommandBuffer> _) {
        dispatch_semaphore_signal(semaphore);
    }];

    encodePass(commandBuffer, _beam, MTLLoadActionDontCare, _decodePipeline, &uniforms, video, nil, nil);
    encodePass(commandBuffer, phosphor, MTLLoadActionDontCare, _persistPipeline, &uniforms, _beam, previous, nil);

    if (settingBool(kSettingCRTEffects) && [self encodeScene:commandBuffer uniforms:&uniforms]) {
        encodeMipmaps(commandBuffer, _downsamplePipeline, phosphor);
        encodePass(commandBuffer, target, MTLLoadActionDontCare, _crtPipeline, &uniforms, phosphor, _scene[0], _scene[1]);
    } else {
        // With CRT Effects off the scene is not drawn: its textures go.
        _scene[0] = _scene[1] = nil;
        encodePass(commandBuffer, target, MTLLoadActionDontCare, _flatPipeline, &uniforms, _beam, nil, nil);
    }

    [commandBuffer presentDrawable:drawable];
    [commandBuffer commit];
}

// For snapshot thumbnails (spec §6.8). The passes are the window's, into
// textures of their own, so the window's phosphor is left alone.
- (NSData *)pngForFrame:(const JukuFrame *)frame width:(NSUInteger)width height:(NSUInteger)height
{
    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Uint
                                                                                    width:JukuRasterBytes
                                                                                   height:JukuRasterLines
                                                                                mipmapped:NO];
    [desc setUsage:MTLTextureUsageShaderRead];
    [desc setStorageMode:_cpuStorage];
    id<MTLTexture> video = [_device newTextureWithDescriptor:desc];
    id<MTLTexture> beam = makeCanvasTexture(_device, MTLPixelFormatR16Float, NO, @"Thumbnail beam");
    id<MTLTexture> phosphor = makeCanvasTexture(_device, MTLPixelFormatRG16Float, YES, @"Thumbnail phosphor");
    desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm_sRGB width:width height:height mipmapped:NO];
    [desc setUsage:MTLTextureUsageRenderTarget];
    [desc setStorageMode:_cpuStorage];
    id<MTLTexture> target = [_device newTextureWithDescriptor:desc];

    if (!video || !beam || !phosphor || !target) {
        return nil;
    }

    [video replaceRegion:MTLRegionMake2D(0, 0, JukuRasterBytes, JukuRasterLines)
             mipmapLevel:0
               withBytes:frame->data
             bytesPerRow:JukuRasterBytes];

    // A long time since the last picture: no afterglow from an old one.
    CRTUniforms uniforms = [self uniformsForTarget:target elapsed:10.0 thumbnail:YES];
    id<MTLCommandBuffer> commandBuffer = [_commandQueue commandBuffer];
    encodePass(commandBuffer, beam, MTLLoadActionDontCare, _decodePipeline, &uniforms, video, nil, nil);
    encodePass(commandBuffer, phosphor, MTLLoadActionDontCare, _persistPipeline, &uniforms, beam, beam, nil);
    id<MTLTexture> scene[kSceneTextures];

    // The thumbnail's scene is its own too: the window's is of another size.
    if (settingBool(kSettingCRTEffects) && [self makeScene:scene for:&uniforms]) {
        encodeMipmaps(commandBuffer, _downsamplePipeline, phosphor);
        [self encodeRoom:commandBuffer];
        encodePass2(commandBuffer, scene[0], scene[1], MTLLoadActionDontCare, _scenePipeline, &uniforms, _room, _badge, nil);
        encodePass(commandBuffer, target, MTLLoadActionDontCare, _crtPipeline, &uniforms, phosphor, scene[0], scene[1]);
    } else {
        encodePass(commandBuffer, target, MTLLoadActionDontCare, _flatPipeline, &uniforms, beam, nil, nil);
    }

    if (_cpuStorage == MTLStorageModeManaged) {
        id<MTLBlitCommandEncoder> blit = [commandBuffer blitCommandEncoder];
        [blit synchronizeResource:target];
        [blit endEncoding];
    }

    [commandBuffer commit];
    [commandBuffer waitUntilCompleted];

    NSBitmapImageRep *image = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
                                                                      pixelsWide:(NSInteger)width
                                                                      pixelsHigh:(NSInteger)height
                                                                   bitsPerSample:8
                                                                 samplesPerPixel:3
                                                                        hasAlpha:NO
                                                                        isPlanar:NO
                                                                  colorSpaceName:NSCalibratedRGBColorSpace
                                                                     bytesPerRow:width * 3
                                                                    bitsPerPixel:24];
    NSMutableData *bgra = [NSMutableData dataWithLength:width * height * 4];
    [target getBytes:[bgra mutableBytes] bytesPerRow:width * 4 fromRegion:MTLRegionMake2D(0, 0, width, height) mipmapLevel:0];
    const uint8_t *from = [bgra bytes];
    uint8_t *to = [image bitmapData];

    for (NSUInteger i = 0; i < width * height; i++) {
        to[3 * i] = from[4 * i + 2];
        to[3 * i + 1] = from[4 * i + 1];
        to[3 * i + 2] = from[4 * i];
    }

    image = [image bitmapImageRepByRetaggingWithColorSpace:[NSColorSpace sRGBColorSpace]];
    return [image representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

@end
