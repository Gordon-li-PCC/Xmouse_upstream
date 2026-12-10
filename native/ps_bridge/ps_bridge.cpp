#include "ps_bridge.h"
#include "ps_store.hpp"
#include "libchiaking/chiaki_ng.hpp"
#include "libchiaking/platform/default.hpp"
#include "libchiaking/platform/storage/default.hpp"
#include "libchiaking/detail/users/signed_in_users.hpp"
#include "libchiaking/detail/users/qr_sign_in.hpp"
#include "libchiaking/detail/play/play.hpp"
#include "libchiaking/detail/play/session_events.hpp"
#include <memory>
#include <mutex>
#include <string>

namespace {
namespace ck=libchiaking;
namespace cp=ck::play;
namespace cc=ck::consoles;
namespace cu=ck::users;
namespace cm=ck::media;
class NoDatacenters final:public cp::DatacenterStore {
    auto load(ck::catalog::ServiceGeneration)->ck::Expected<std::vector<cp::DatacenterMeasurement>,Error> override {return std::vector<cp::DatacenterMeasurement>{};}
    auto save(ck::catalog::ServiceGeneration,std::span<const cp::DatacenterMeasurement>)->ck::Expected<void,Error> override {return {};}
};
std::string json_string(std::string_view in) {
    std::string out="\"";
    for(unsigned char c:in){if(c=='"'||c=='\\'){out+='\\';out+=static_cast<char>(c);}else if(c<32){out+=' ';}else out+=static_cast<char>(c);}return out+'"';
}
class Engine final:public cm::MediaSink,public cp::SessionEvents {
public:
    XspPsCallbacks cb;
    ck::platform::DefaultPlatform platform;
    xsp::Store store;
    NoDatacenters datacenters;
    ck::platform::DefaultStorageProvider records;
    std::optional<ck::ChiakiNg> library;
    std::shared_ptr<cu::PsUser> user;
    std::shared_ptr<cp::Session> session;
    std::mutex stop_mutex;
    ck::platform::StopSource operation_stop;

    Engine(XspPsCallbacks callbacks,std::span<const std::byte> blob,const char* cache)
      :cb(callbacks),store(cb,blob),records(cache?cache:"") {
        auto opened=ck::ChiakiNg::open(platform.factory(),{store.users,store.consoles,datacenters,nullptr,records});
        if(!opened)throw std::runtime_error("PS providers unavailable");library.emplace(std::move(*opened));
        auto restored=library->users().welcome_back();if(!restored)throw std::runtime_error("PS credential restore failed");
        if(!library->consoles().remember_saved())throw std::runtime_error("PS console restore failed");
        for(auto& u:restored->users)if(u->is_signed_in()){user=u;break;}
        account();paired();
    }
    ~Engine() override {cancel();stop();session.reset();library.reset();}
    void event(uint32_t kind,int code,std::string_view a={},std::string_view b={}) const {
        cb.event(cb.user,kind,code,reinterpret_cast<const uint8_t*>(a.data()),a.size(),reinterpret_cast<const uint8_t*>(b.data()),b.size());
    }
    int fail(std::string_view msg) const {event(2,0,msg);return 0;}
    ck::platform::StopToken begin() {std::lock_guard l(stop_mutex);return operation_stop.token();}
    void reset_cancel() {std::lock_guard l(stop_mutex);operation_stop=ck::platform::StopSource{};}
    void cancel() {std::lock_guard l(stop_mutex);(void)operation_stop.request_stop();}
    void account(){event(3,user?1:0,user?user->online_id():"",user?std::to_string(user->account_id().value()):"");}
    void paired() {
        std::string json="[";bool first=true;
        for(const auto& c:library->consoles().everything()) {
            if(!user||!c->is_paired_with(*user))continue;
            if(!first)json+=',';first=false;auto host=c->last_address();
            json+="{\"id\":"+json_string(c->hardware_id().text())+",\"name\":"+json_string(c->name())+",\"address\":"+json_string(host?host->text():"")+",\"generation\":"+(c->generation()==cc::Generation::ps5?"5":"4")+"}";
        }event(9,0,json+"]");
    }
    bool authorised(const ck::platform::StopToken& stop) {
        if(!user||!user->is_signed_in()){fail("请先登录 PSN 账号。");return false;}
        event(1,0,"正在确认 PSN 登录凭证…");auto kept=user->stay_signed_in(stop);
        if(!kept||!user->is_signed_in()||user->is_expired()){fail("PSN 登录凭证无法续期，请重新登录后再配对或串流。");return false;}return true;
    }
    int login(const char* correlation) {
        if(session)return fail("请先结束当前 PS 会话。");auto stop=begin();event(1,0,"正在准备 PSN 登录…");
        auto device=cu::DeviceId::generate(platform.random());if(!device)return fail("无法生成 PSN 设备标识。");
        // Reuse the DUID already associated with the returning account.
        auto saved=store.users.load_saved_users();if(saved&&user)for(const auto& u:*saved)if(u.account==user->account_id()&&u.device)device.emplace(u.device->clone());
        auto result=library->users().sign_in_with_qr(*device,correlation,stop,[this](const cu::QrSignInState& s){
            if(s.step()==cu::QrSignInStep::awaiting_approval)event(4,0,s.approval_url(),s.user_code());
            else if(s.step()==cu::QrSignInStep::signing_in)event(1,0,"已获授权，正在完成 PSN 登录…");
        },cu::QrSignInOptions{}.device_name("XStreamPad"));
        event(4,0);
        if(!result){const auto& e=result.error();return fail("PSN 登录失败（"+std::string(e.name())+"，HTTP "+std::to_string(e.http_status())+"，步骤 "+std::string(e.step())+"）。请重试或检查网络。");}
        user=*result;
        // This test UI exposes one account. Do not restore a previously used
        // account in preference to the account just selected by the user.
        if(saved)for(const auto& old:*saved)if(old.account!=user->account_id()){
            if(!library->sign_out(old.account))return fail("新账号已登录，但旧账号凭证未能移除，请退出登录后重试。");
        }
        account();paired();
        if(!user->is_saved())return fail("PSN 已登录，但凭证加密保存失败；关闭软件后需要重新登录。");
        event(1,0,"PSN 已登录，凭证已加密保存。");return 1;
    }
    int logout() {
        stop();if(user){auto id=user->account_id();auto result=library->sign_out(id);user.reset();account();paired();if(!result)return fail("已退出登录，但删除保存的 PSN 凭证失败，请检查配置目录权限。");}
        account();paired();event(1,0,"已退出 PSN 登录。");return 1;
    }
    int hosts(uint32_t generation) {
        auto stop=begin();if(!authorised(stop))return 0;
        auto result=library->consoles().consoles_on_account(*user,generation==5?cc::Generation::ps5:cc::Generation::ps4,stop);
        if(!result)return fail("PSN 主机查询失败，请检查账号和主机的远程游玩设置。");
        std::string json="[";bool first=true;for(const auto& c:*result){if(!first)json+=',';first=false;json+="{\"name\":"+json_string(c.name())+",\"enabled\":"+(c.remote_play_enabled()?"true":"false")+",\"generation\":"+(c.generation()==cc::Generation::ps5?"5":"4")+"}";}event(8,0,json+"]");
        event(1,0,generation==5?"PSN 查询完成；局域网配对仍需主机的内网 IP 和配对码。":"PSN 不逐台列出 PS4；请在同一局域网搜索，或填写 PS4 内网 IP。");return 1;
    }
    int pair(const char* addr,uint32_t generation,const char* digits) {
        if(session)return fail("请先结束当前 PS 会话。");auto stop=begin();if(!authorised(stop))return 0;
        auto gen=generation==5?cc::Generation::ps5:cc::Generation::ps4;auto host=cc::Host::create(addr,gen);auto pin=cc::PairingPin::parse(digits);
        if(!host||!pin)return fail("请填写主机内网 IP 和 8 位配对码。");event(1,0,"正在与 PS 主机配对…");
        auto result=library->consoles().pair_at_home(*user,*host,gen,std::move(*pin),stop);
        if(!result){auto& e=result.error();return fail("PS 配对失败（原因 "+std::to_string(static_cast<int>(e.reason))+"，HTTP "+std::to_string(e.http_status.value_or(0))+"）。请重新生成 8 位码，确认同一局域网和远程游玩设置。");}
        paired();event(10,0,(*result)->hardware_id().text());event(1,0,"主机已配对，密钥已加密保存，可以开始电脑串流。");return 1;
    }
    int start(const char* hardware,const char* address,uint32_t bitrate) {
        if(session){if(session->state()!=cp::SessionState::ended)return fail("已有 PS 会话正在运行。");stop();}
        auto stop_token=begin();if(!authorised(stop_token))return 0;
        auto id=cc::HardwareId::parse(hardware);auto console=id?library->consoles().find(*id):nullptr;
        if(!console||!console->is_paired_with(*user))return fail("该主机尚未与当前 PSN 账号配对，请先输入 8 位码配对。");
        auto host=cc::Host::create(address,console->generation());if(!host)return fail("主机内网 IP 无效。");
        if(!console->moved_to(*host))return fail("无法更新主机地址，请重新配对。");
        event(1,0,"正在确认主机已开机…");auto presence=console->check(stop_token);
        if(!presence||*presence!=cc::Presence::ready)return fail("本测试版暂不唤醒 PS 主机。请手动开机并启用远程游玩后再连接。");
        cp::Preferences prefs;auto picture=cp::PictureRequest::create(720,60,bitrate?std::clamp(bitrate,2000U,100000U):10000,cm::VideoCodec::h264);
        prefs.picture=*picture;prefs.sound=*cp::SoundRequest::create(2);prefs.sound=*prefs.sound.capped_at(2);prefs.reconnect_after_drop=false;
        // check() above gates rest mode; this test build never calls wake APIs.
        auto started=library->play().start_on_console(user,console,prefs,*this,*this);
        if(!started)return fail("PS 串流未能发起（原因 "+std::to_string(static_cast<int>(started.error().kind()))+"）。请检查主机远程游玩和配对状态。");
        session=std::move(*started);return 1;
    }
    void stop(){if(session){(void)session->controllers().send(ck::controllers::SeatNumber::first(),{});(void)session->leave(cp::Leave::disconnect);session->wait_until_ended();session.reset();}}
    void on_state(cp::SessionState state) override {event(5,static_cast<int>(state));}
    void on_ended(const cp::Outcome& out) override {
        const bool normal=out.succeeded()||out.was_left();
        std::string message=normal?"PS 会话已结束。":"PS 会话连接失败或已断开。请检查主机远程游玩、配对账号和局域网连接。";
        if(!normal){
            // Stable numeric reasons are useful to remote testers without
            // exposing credentials, device identifiers or raw HTTP traffic.
            message+=" [结束="+std::to_string(static_cast<int>(out.ending()));
            if(const auto* reason=out.reason())message+=",原因="+std::to_string(static_cast<int>(reason->cause()))+",步骤="+std::to_string(static_cast<int>(reason->step()))+",HTTP="+std::to_string(reason->http_status())+",主机="+std::to_string(reason->console_reason());
            if(out.quit())message+=",断开="+std::to_string(static_cast<int>(out.quit()->reason()));
            message+="]";
        }
        event(6,normal?0:1,message);
    }
    void on_login_pin_needed(bool wrong) override {event(7,wrong?1:0);}
    void on_connect_progress(const cp::ConnectProgress& progress) override {event(11,static_cast<int>(progress.step));}
    void on_picture_blocked(bool blocked) override {event(12,blocked?1:0);}
    void on_stream_description(const cm::StreamDescription&) override {}
    auto on_video(const cm::VideoUnit& unit)->cm::VideoResult override {
        if(unit.hevc())return {cm::VideoVerdict::format_failed,1};
        auto h=unit.profile_header();auto f=unit.frame().bytes();
        auto flags=unit.frame().suppress_presentation()?2U:0U;
        int accepted=cb.video(cb.user,reinterpret_cast<const uint8_t*>(h.data()),h.size(),reinterpret_cast<const uint8_t*>(f.data()),f.size(),flags);
        return {accepted?cm::VideoVerdict::accepted:cm::VideoVerdict::dropped,0};
    }
    void on_video_gap() override {cb.video(cb.user,nullptr,0,nullptr,0,1);}
    auto on_audio(const cm::AudioUnit& unit)->cm::AudioResult override {
        if(unit.voice||unit.controller_speaker)return {};
        if(unit.format.channels<1||unit.format.channels>2||unit.format.rate!=48000||(unit.raw_pcm&&unit.format.bits!=16))return {cm::AudioVerdict::failed,1};
        if(unit.kind==cm::AudioUnit::Kind::format)return {};
        int accepted=cb.audio(cb.user,reinterpret_cast<const uint8_t*>(unit.bytes.data()),unit.bytes.size(),unit.format.channels,unit.format.rate,unit.raw_pcm?1U:0U,unit.format.frame_size);
        return {accepted?cm::AudioVerdict::accepted:cm::AudioVerdict::failed,0};
    }
    void on_feedback(const ck::controllers::ControllerFeedback&) override {}
    auto decoder_name()const->std::string_view override{return "XStreamPad H264";}
};
template<class F> int guarded(void* p,F f){if(!p)return 0;auto& e=*static_cast<Engine*>(p);try{return f(e);}catch(...){return e.fail("PS 核心操作未完成，请检查配置或重启测试版。");}}
}
extern "C" {
uint32_t xsp_ps_abi(){return 1;}
void* xsp_ps_create(const XspPsCallbacks* cb,const uint8_t* data,size_t size,const char* cache){
    if(!cb||cb->abi!=1||cb->size!=sizeof(XspPsCallbacks)||!cb->event||!cb->save||!cb->video||!cb->audio||size>4*1024*1024||(!data&&size))return nullptr;
    try{return new Engine(*cb,{reinterpret_cast<const std::byte*>(data),size},cache);}catch(...){cb->event(cb->user,2,0,reinterpret_cast<const uint8_t*>("PS 核心初始化失败，凭证文件可能已损坏。"),sizeof("PS 核心初始化失败，凭证文件可能已损坏。")-1,nullptr,0);return nullptr;}
}
void xsp_ps_destroy(void* p){try{delete static_cast<Engine*>(p);}catch(...){}}
void xsp_ps_cancel(void* p){if(p)static_cast<Engine*>(p)->cancel();}
void xsp_ps_reset_cancel(void* p){if(p)static_cast<Engine*>(p)->reset_cancel();}
int32_t xsp_ps_login(void* p,const char* c){return guarded(p,[&](Engine& e){return c?e.login(c):0;});}
int32_t xsp_ps_logout(void* p){return guarded(p,[](Engine& e){return e.logout();});}
int32_t xsp_ps_account_hosts(void* p,uint32_t g){return guarded(p,[&](Engine& e){return e.hosts(g);});}
int32_t xsp_ps_pair(void* p,const char* a,uint32_t g,const char* pin){return guarded(p,[&](Engine& e){return a&&pin?e.pair(a,g,pin):0;});}
int32_t xsp_ps_start(void* p,const char* id,const char* a,uint32_t b){return guarded(p,[&](Engine& e){return id&&a?e.start(id,a,b):0;});}
void xsp_ps_stop(void* p){(void)guarded(p,[](Engine& e){e.stop();return 1;});}
int32_t xsp_ps_send(void* p,const XspPsPad* pad){return guarded(p,[&](Engine& e){if(!pad||!e.session)return 0;ck::controllers::ControllerState state;state.buttons=pad->buttons;state.left_x=pad->lx;state.left_y=pad->ly;state.right_x=pad->rx;state.right_y=pad->ry;state.l2=pad->lt;state.r2=pad->rt;return e.session->controllers().send(ck::controllers::SeatNumber::first(),state)?1:0;});}
int32_t xsp_ps_login_pin(void* p,const char* pin){return guarded(p,[&](Engine& e){if(!pin||!e.session)return 0;auto code=ck::AccessCode::parse(pin);return code&&e.session->login_pin().submit(std::move(*code))?1:0;});}
void xsp_ps_recover_video(void* p){(void)guarded(p,[](Engine& e){if(e.session)(void)e.session->request_keyframe();return 1;});}
void xsp_ps_video_presented(void* p){(void)guarded(p,[](Engine& e){if(e.session)(void)e.session->video_presented();return 1;});}
}
