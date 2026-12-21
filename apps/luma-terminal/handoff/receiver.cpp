#include <windows.h>
#include <wrl.h>
#include <memory>
#include "Handoff.h"

using namespace Microsoft::WRL;
using Classic = RuntimeClassFlags<ClassicCom>;
constexpr GUID terminalClass = {0xc7e1ee99,0x930d,0x4310,{0x97,0x46,0x46,0xf1,0xb1,0x32,0xb6,0xa2}};

struct Close {
    void operator()(HANDLE h) const noexcept { CloseHandle(h); }
};
using Handle = std::unique_ptr<void,Close>;
struct Incoming {
    HANDLE reader, writer, signal, reference, server, client, accepted;
    WORD show;
};
static DWORD proxyCookie = 0;

// 仅在当前进程内注册接口封送代理。
extern "C" __declspec(dllexport) HRESULT WINAPI LumaInitProxy() noexcept {
    auto result = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    if (FAILED(result)) return result;
    ComPtr<IPSFactoryBuffer> buffer;
    const auto& iid = IID_ITerminalHandoff3;
    result = DllGetClassObject(iid, IID_PPV_ARGS(&buffer));
    if (SUCCEEDED(result)) {
        result = CoRegisterClassObject(iid, buffer.Get(), CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &proxyCookie);
        if (SUCCEEDED(result)) result = CoRegisterPSClsid(iid, iid);
    }
    return result;
}
extern "C" __declspec(dllexport) void WINAPI LumaFinishProxy() noexcept {
    if (proxyCookie) CoRevokeClassObject(proxyCookie);
    CoUninitialize();
}

class Receiver final : public RuntimeClass<Classic,ITerminalHandoff3> {
public:
    Handle ready{CreateEventW(nullptr,TRUE,FALSE,nullptr)};
    Handle accepted{CreateEventW(nullptr,TRUE,FALSE,nullptr)};
    volatile LONG claimed = 0;
    Handle reader, writer, signal, reference, server, client;
    WORD show = SW_NORMAL;

    STDMETHOD(EstablishPtyHandoff)(HANDLE* in, HANDLE* out, HANDLE notify, HANDLE ref, HANDLE host, HANDLE app, const TERMINAL_STARTUP_INFO* info) override {
        if (!in || !out || !info) return E_POINTER;
        *in = *out = nullptr;
        if (InterlockedCompareExchange(&claimed,1,0)) return E_UNEXPECTED;
        if (!GetProcessId(app) || !GetProcessId(host)) return E_INVALIDARG;
        auto copy = [](HANDLE h, Handle& result) {
            HANDLE dup{};
            if (!DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &dup, 0, FALSE, DUPLICATE_SAME_ACCESS)) return false;
            result.reset(dup);
            return true;
        };
        if (!copy(notify,signal) || !copy(ref,reference) || !copy(host,server) || !copy(app,client))
            return HRESULT_FROM_WIN32(GetLastError());
        HANDLE readEnd{}, writeEnd{};
        if (!CreatePipe(&readEnd,&writeEnd,nullptr,131072)) return HRESULT_FROM_WIN32(GetLastError());
        Handle remoteIn{readEnd};
        writer.reset(writeEnd);
        if (!CreatePipe(&readEnd,&writeEnd,nullptr,131072)) return HRESULT_FROM_WIN32(GetLastError());
        reader.reset(readEnd);
        show = info->wShowWindow;
        Handle remoteOut{writeEnd};
        SetEvent(ready.get());
        if (WaitForSingleObject(accepted.get(),15000) != WAIT_OBJECT_0) return E_ABORT;
        *in = remoteIn.release();
        *out = remoteOut.release();
        return S_OK;
    }
};
class Factory final : public RuntimeClass<Classic,IClassFactory> {
public:
    ComPtr<Receiver> receiver = Make<Receiver>();
    STDMETHOD(CreateInstance)(IUnknown* outer, REFIID iid, void** result) override {
        if (outer) return CLASS_E_NOAGGREGATION;
        return receiver->QueryInterface(iid,result);
    }
    STDMETHOD(LockServer)(BOOL) override { return S_OK; }
};

// 每次激活只接收一个控制台。
extern "C" __declspec(dllexport) HRESULT WINAPI LumaReceive(Incoming* result) noexcept {
    if (!result) return E_POINTER;
    auto factory = Make<Factory>();
    if (!factory || !factory->receiver || !factory->receiver->ready || !factory->receiver->accepted) return E_OUTOFMEMORY;
    auto& r = *factory->receiver.Get();
    DWORD cookie{};
    auto hr = CoRegisterClassObject(terminalClass,factory.Get(),CLSCTX_LOCAL_SERVER,REGCLS_SINGLEUSE,&cookie);
    if (FAILED(hr)) return hr;
    auto wait = WaitForSingleObject(r.ready.get(),20000);
    CoRevokeClassObject(cookie);
    if (wait != WAIT_OBJECT_0) return HRESULT_FROM_WIN32(ERROR_TIMEOUT);
    HANDLE ready{};
    if (!DuplicateHandle(GetCurrentProcess(),r.accepted.get(),GetCurrentProcess(),&ready,EVENT_MODIFY_STATE,FALSE,0)) return HRESULT_FROM_WIN32(GetLastError());
    *result = {r.reader.release(),r.writer.release(),r.signal.release(),r.reference.release(),r.server.release(),r.client.release(),ready,r.show};
    return S_OK;
}
