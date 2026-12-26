// DXGI primary display -> D3D11 video scaler -> NVENC. SDK ABI: nv-codec-headers n12.1.14.0.
#define NOMINMAX
#include <windows.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <wrl/client.h>
#include <algorithm>
#include <new>
#include "nvEncodeAPI.h"
using Microsoft::WRL::ComPtr;
#define CHECK(x) if (!(x)) return -__LINE__
struct Desktop {
    HMODULE driver{};
    NV_ENCODE_API_FUNCTION_LIST api{};
    void *enc{}, *registered{}, *output{};
    ComPtr<ID3D11Device> dev;
    ComPtr<ID3D11DeviceContext> ctx;
    ComPtr<IDXGIOutputDuplication> dup;
    ComPtr<ID3D11Texture2D> tex, source;
    ComPtr<ID3D11VideoDevice> vd;
    ComPtr<ID3D11VideoContext> vc;
    ComPtr<ID3D11VideoProcessorEnumerator> ve;
    ComPtr<ID3D11VideoProcessor> vp;
    ComPtr<ID3D11VideoProcessorInputView> in;
    ComPtr<ID3D11VideoProcessorOutputView> out;
    UINT w{}, h{}, seq{};
    bool valid{};
    NV_ENC_CONFIG current{};
    NV_ENC_INITIALIZE_PARAMS settings{};
    int bitrate(UINT mbps) {
        CHECK(mbps>=10 && mbps<=100);
        auto cfg=current;
        cfg.rcParams.averageBitRate=cfg.rcParams.maxBitRate=mbps*1000000u;
        NV_ENC_RECONFIGURE_PARAMS change{};
        change.version=NV_ENC_RECONFIGURE_PARAMS_VER;
        change.reInitEncodeParams=settings;
        change.reInitEncodeParams.encodeConfig=&cfg;
        CHECK(!api.nvEncReconfigureEncoder(enc,&change));
        current=cfg;
        return 0;
    }
    ~Desktop() {
        if (output) api.nvEncDestroyBitstreamBuffer(enc,output);
        if (registered) api.nvEncUnregisterResource(enc,registered);
        if (enc) api.nvEncDestroyEncoder(enc);
        if (driver) FreeLibrary(driver);
    }
    int init(UINT width, UINT height, UINT fps) {
        w=width; h=height;
        driver=LoadLibraryExW(L"nvEncodeAPI64.dll",nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32);
        CHECK(driver);
        using Create = NVENCSTATUS (NVENCAPI *)(NV_ENCODE_API_FUNCTION_LIST*);
        auto create=reinterpret_cast<Create>(GetProcAddress(driver,"NvEncodeAPICreateInstance"));
        api.version=NV_ENCODE_API_FUNCTION_LIST_VER;
        CHECK(create && !create(&api));
        CHECK(SUCCEEDED(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_HARDWARE,nullptr,D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            nullptr,0,D3D11_SDK_VERSION,&dev,nullptr,&ctx)));
        ComPtr<IDXGIDevice> dx;
        ComPtr<IDXGIAdapter> adapter;
        CHECK(SUCCEEDED(dev.As(&dx)) && SUCCEEDED(dx->GetAdapter(&adapter)));
        DXGI_OUTPUT_DESC d{};
        for(UINT i=0;;++i) {
            ComPtr<IDXGIOutput> display;
            CHECK(SUCCEEDED(adapter->EnumOutputs(i,&display)));
            CHECK(SUCCEEDED(display->GetDesc(&d)));
            if (!d.AttachedToDesktop || d.DesktopCoordinates.left || d.DesktopCoordinates.top) continue;
            CHECK(d.Rotation==DXGI_MODE_ROTATION_IDENTITY);
            ComPtr<IDXGIOutput1> monitor;
            CHECK(SUCCEEDED(display.As(&monitor)) && SUCCEEDED(monitor->DuplicateOutput(dev.Get(),&dup)));
            break;
        }
        D3D11_TEXTURE2D_DESC t{};
        t.Width=w; t.Height=h; t.MipLevels=t.ArraySize=t.SampleDesc.Count=1;
        t.Format=DXGI_FORMAT_B8G8R8A8_UNORM;
        t.BindFlags=D3D11_BIND_RENDER_TARGET;
        CHECK(SUCCEEDED(dev->CreateTexture2D(&t,nullptr,&tex)));
        if(w!=UINT(d.DesktopCoordinates.right)||h!=UINT(d.DesktopCoordinates.bottom)){
            t.Width=d.DesktopCoordinates.right; t.Height=d.DesktopCoordinates.bottom;
            t.BindFlags=D3D11_BIND_RENDER_TARGET;
            CHECK(SUCCEEDED(dev->CreateTexture2D(&t,nullptr,&source)));
            CHECK(SUCCEEDED(dev.As(&vd)) && SUCCEEDED(ctx.As(&vc)));
            D3D11_VIDEO_PROCESSOR_CONTENT_DESC cd{};
            cd.InputWidth=t.Width; cd.InputHeight=t.Height; cd.OutputWidth=w; cd.OutputHeight=h;
            cd.InputFrameRate=cd.OutputFrameRate={fps,1};
            cd.InputFrameFormat=D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
            cd.Usage=D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
            CHECK(SUCCEEDED(vd->CreateVideoProcessorEnumerator(&cd,&ve)));
            CHECK(SUCCEEDED(vd->CreateVideoProcessor(ve.Get(),0,&vp)));
            D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC a{};
            a.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC b{};
            b.ViewDimension=D3D11_VPOV_DIMENSION_TEXTURE2D;
            CHECK(SUCCEEDED(vd->CreateVideoProcessorInputView(source.Get(),ve.Get(),&a,&in)));
            CHECK(SUCCEEDED(vd->CreateVideoProcessorOutputView(tex.Get(),ve.Get(),&b,&out)));
            vc->VideoProcessorSetStreamAutoProcessingMode(vp.Get(),0,FALSE);
        }
        NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS op{};
        op.version=NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER; op.apiVersion=NVENCAPI_VERSION;
        op.device=dev.Get(); op.deviceType=NV_ENC_DEVICE_TYPE_DIRECTX;
        CHECK(!api.nvEncOpenEncodeSessionEx(&op,&enc));
        NV_ENC_INITIALIZE_PARAMS p{};
        p.version=NV_ENC_INITIALIZE_PARAMS_VER; p.encodeGUID=NV_ENC_CODEC_H264_GUID;
        p.presetGUID=NV_ENC_PRESET_P2_GUID; p.tuningInfo=NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY;
        NV_ENC_PRESET_CONFIG preset{};
        preset.version=NV_ENC_PRESET_CONFIG_VER; preset.presetCfg.version=NV_ENC_CONFIG_VER;
        CHECK(!api.nvEncGetEncodePresetConfigEx(enc,p.encodeGUID,p.presetGUID,p.tuningInfo,&preset));
        auto &cfg=preset.presetCfg;
        cfg.frameIntervalP=1; cfg.gopLength=fps*2;
        cfg.profileGUID=NV_ENC_H264_PROFILE_HIGH_GUID;
        auto &avc=cfg.encodeCodecConfig.h264Config;
        avc.repeatSPSPPS=1; avc.idrPeriod=cfg.gopLength;
        auto &rc=cfg.rcParams;
        rc.rateControlMode=NV_ENC_PARAMS_RC_CBR; rc.zeroReorderDelay=1; rc.enableLookahead=0;
        rc.averageBitRate=rc.maxBitRate=(w>=2200?28000000u:w>=1600?16000000u:9000000u)*(fps>60?3:2)/2;
        rc.vbvBufferSize=rc.vbvInitialDelay=rc.averageBitRate/fps*3;
        p.encodeWidth=p.darWidth=w; p.encodeHeight=p.darHeight=h;
        p.frameRateNum=fps; p.frameRateDen=1; p.enablePTD=1; p.encodeConfig=&cfg;
        CHECK(!api.nvEncInitializeEncoder(enc,&p));
        current=cfg; settings=p; settings.encodeConfig=&current;
        NV_ENC_REGISTER_RESOURCE r{};
        r.version=NV_ENC_REGISTER_RESOURCE_VER; r.width=w; r.height=h;
        r.resourceType=NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX; r.resourceToRegister=tex.Get();
        r.bufferFormat=NV_ENC_BUFFER_FORMAT_ARGB;
        CHECK(!api.nvEncRegisterResource(enc,&r)); registered=r.registeredResource;
        NV_ENC_CREATE_BITSTREAM_BUFFER buf{}; buf.version=NV_ENC_CREATE_BITSTREAM_BUFFER_VER;
        CHECK(!api.nvEncCreateBitstreamBuffer(enc,&buf)); output=buf.bitstreamBuffer;
        return 0;
    }
    int frame(bool force, unsigned char* dst, UINT cap) {
        DXGI_OUTDUPL_FRAME_INFO info{};
        ComPtr<IDXGIResource> resource;
        // The sender owns the deadline and retries empty polls. Do not block
        // control traffic or let a Windows timeout consume a high-FPS slot.
        auto hr=dup->AcquireNextFrame(0,&info,&resource);
        if(hr==DXGI_ERROR_WAIT_TIMEOUT) {
            if(!force || !valid) return 0;
        } else {
            CHECK(SUCCEEDED(hr));
            bool update=info.LastPresentTime.QuadPart || !valid;
            ComPtr<ID3D11Texture2D> screen;
            CHECK(SUCCEEDED(resource.As(&screen)));
            if(update) ctx->CopyResource(source?source.Get():tex.Get(),screen.Get());
            CHECK(SUCCEEDED(dup->ReleaseFrame()));
            if(!update && !force) return 0;
            if(update && source) {
                D3D11_VIDEO_PROCESSOR_STREAM stream{};
                stream.Enable=TRUE; stream.pInputSurface=in.Get();
                CHECK(SUCCEEDED(vc->VideoProcessorBlt(vp.Get(),out.Get(),0,1,&stream)));
            }
            valid=true;
        }
        NV_ENC_MAP_INPUT_RESOURCE map{};
        map.version=NV_ENC_MAP_INPUT_RESOURCE_VER; map.registeredResource=registered;
        CHECK(!api.nvEncMapInputResource(enc,&map));
        NV_ENC_PIC_PARAMS pic{};
        pic.version=NV_ENC_PIC_PARAMS_VER; pic.inputWidth=w; pic.inputHeight=h;
        pic.inputBuffer=map.mappedResource; pic.bufferFmt=map.mappedBufferFmt;
        pic.outputBitstream=output; pic.pictureStruct=NV_ENC_PIC_STRUCT_FRAME;
        pic.inputTimeStamp=++seq;
        if(force) pic.encodePicFlags=NV_ENC_PIC_FLAG_FORCEIDR|NV_ENC_PIC_FLAG_OUTPUT_SPSPPS;
        auto status=api.nvEncEncodePicture(enc,&pic);
        NV_ENC_LOCK_BITSTREAM lock{};
        lock.version=NV_ENC_LOCK_BITSTREAM_VER; lock.outputBitstream=output;
        if(status || api.nvEncLockBitstream(enc,&lock)) {
            api.nvEncUnmapInputResource(enc,map.mappedResource);
            return -__LINE__;
        }
        UINT n=lock.bitstreamSizeInBytes;
        if(n<=cap) memcpy(dst,lock.bitstreamBufferPtr,n);
        api.nvEncUnlockBitstream(enc,output);
        api.nvEncUnmapInputResource(enc,map.mappedResource);
        CHECK(n<=cap);
        return int(n);
    }
};
extern "C" int qt_open(Desktop** out,UINT w,UINT h,UINT fps){
    auto d=new(std::nothrow) Desktop;
    CHECK(d);
    int err=d->init(w,h,fps);
    if(err) delete d; else *out=d;
    return err;
}
extern "C" int qt_frame(Desktop* d,int force,unsigned char* dst,UINT cap){return d->frame(force!=0,dst,cap);}
extern "C" void qt_close(Desktop* d){delete d;}
extern "C" int qt_rate(Desktop* d,UINT rate){return d->bitrate(rate);}
#ifdef QT_VIDEO_TEST
#include <cstdio>
#include <chrono>
int main(){
    static unsigned char bytes[2000000];
    for(UINT w:{1280u,1920u,2560u}){
        Desktop* d{};
        int e=qt_open(&d,w,w*9/16,120);
        if(e){printf("init %d\n",e);return 1;}
        int count=0;
        auto start=std::chrono::steady_clock::now();
        for(int i=0;i<60;i++){
            if(i%20==0 && qt_rate(d,i==0?10:i==20?100:24)) return 2;
            int n=qt_frame(d,1,bytes,sizeof(bytes));
            if(n<0){printf("error %d\n",n);return 1;}
            if(n>0){
                if(!count)printf("%u first %d bytes prefix %02x%02x%02x%02x%02x\n",w,n,bytes[0],bytes[1],bytes[2],bytes[3],bytes[4]);
                count++;
            }
        }
        printf("%d frames in %lld ms\n",count,(long long)std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now()-start).count());
        qt_close(d);
        if(!count)return 1;
    }
}
#endif
