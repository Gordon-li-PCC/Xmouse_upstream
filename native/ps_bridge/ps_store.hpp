#pragma once
#include "ps_bridge.h"
#include "libchiaking/detail/users/credential_store.hpp"
#include "libchiaking/detail/consoles/console_store.hpp"
#include <windows.h>
#include <algorithm>
#include <limits>
#include <mutex>
#include <stdexcept>

namespace xsp {
namespace ck = libchiaking;
namespace cu = ck::users;
namespace cc = ck::consoles;
using Time = cu::SavedSignIn::Time;

// Versioned, bounded binary storage. No plaintext file is ever written here.
// The sole persistence callback goes through the application's DPAPI store.
struct Writer {
    std::vector<std::byte> bytes;
    ~Writer() { if (!bytes.empty()) SecureZeroMemory(bytes.data(), bytes.size()); }
    void num(uint64_t n) { for (unsigned i=0;i<8;++i) bytes.push_back(std::byte(n >> (i*8))); }
    void text(std::string_view s) {
        if (s.size()>65536) throw std::runtime_error("store field too large");
        num(s.size()); auto b=std::as_bytes(std::span(s)); bytes.insert(bytes.end(),b.begin(),b.end());
    }
    void time(std::optional<Time> t) {
        num(t ? static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::seconds>(t->time_since_epoch()).count())
              : std::numeric_limits<uint64_t>::max());
    }
    template<class F> void optional(bool present, F f) { num(present?1:0); if(present) f(); }
};
struct Reader {
    std::span<const std::byte> bytes;
    size_t at{};
    uint64_t num() {
        if(bytes.size()-at<8) throw std::runtime_error("truncated store");
        uint64_t n=0;for(unsigned i=0;i<8;++i)n|=std::to_integer<uint64_t>(bytes[at++])<<(i*8);return n;
    }
    size_t count(size_t max) { auto n=num();if(n>max)throw std::runtime_error("invalid store count");return static_cast<size_t>(n); }
    std::string_view text() {
        auto n=count(65536);if(n>bytes.size()-at)throw std::runtime_error("truncated store");
        auto out=std::string_view(reinterpret_cast<const char*>(bytes.data()+at),n);at+=n;return out;
    }
    bool present() { return count(1)!=0; }
    std::optional<Time> time() {
        auto n=num();if(n==std::numeric_limits<uint64_t>::max())return {};
        // Keep corrupt timestamps away from chrono overflow on Windows.
        if(n>4102444800ULL)throw std::runtime_error("invalid store time");
        return Time{std::chrono::seconds(n)};
    }
};
template<class T> T required(std::optional<T> value) {
    if(!value)throw std::runtime_error("invalid stored value");return std::move(*value);
}
inline std::string hex(std::span<const std::byte> b) {
    constexpr char digits[]="0123456789abcdef";std::string out;out.reserve(b.size()*2);
    for(auto v:b){auto n=std::to_integer<unsigned>(v);out.push_back(digits[n>>4]);out.push_back(digits[n&15]);}return out;
}
template<size_t N> std::array<std::byte,N> unhex(std::string_view s) {
    if(s.size()!=N*2)throw std::runtime_error("invalid stored key");std::array<std::byte,N> out{};
    auto digit=[](char c)->unsigned{if(c>='0'&&c<='9')return unsigned(c-'0');if(c>='a'&&c<='f')return unsigned(c-'a'+10);throw std::runtime_error("invalid stored hex");};
    for(size_t i=0;i<N;++i)out[i]=std::byte((digit(s[i*2])<<4)|digit(s[i*2+1]));return out;
}
inline void write_user(Writer& w,const cu::SavedSignIn& u) {
    w.num(u.account.value());w.text(u.online_id);w.text(u.npsso.view());
    w.optional(u.store.has_value(),[&]{w.text(u.store->token.view());w.time(u.store->expires_at);w.time(u.store->obtained_at);});
    w.optional(u.store_refresh.has_value(),[&]{w.text(u.store_refresh->token.view());w.time(u.store_refresh->obtained_at);w.time(u.store_refresh->expires_at);});
    w.optional(u.remote_play.has_value(),[&]{w.text(u.remote_play->token.view());w.time(u.remote_play->expires_at);w.time(u.remote_play->obtained_at);});
    w.optional(u.remote_play_refresh.has_value(),[&]{w.text(u.remote_play_refresh->token.view());w.time(u.remote_play_refresh->obtained_at);w.time(u.remote_play_refresh->expires_at);});
    w.optional(u.region.has_value(),[&]{w.text(u.region->country);w.text(u.region->language);});
    w.text(u.device?u.device->view():std::string_view{});w.time(u.npsso_obtained_at);w.time(u.npsso_expires_at);
    w.text(u.context.legal_country().value_or(""));w.text(u.context.locale().value_or(""));
    w.num(u.context.age()?static_cast<uint64_t>(*u.context.age()):999);
    w.num(u.context.is_child()?(*u.context.is_child()?1:0):2);w.time(u.context.issued_at());
}
inline cu::SavedSignIn read_user(Reader& r) {
    auto account=ck::AccountId(r.num());auto name=std::string(r.text());auto seed=cu::Npsso(r.text());
    cu::SavedSignIn u{account,std::move(name),std::move(seed)};
    if(r.present()){auto t=cu::AppToken(r.text());auto e=required(r.time());auto o=r.time();u.store.emplace(std::move(t),e,o);}
    if(r.present()){auto t=cu::AppRefreshToken(r.text());auto o=r.time();auto e=r.time();u.store_refresh.emplace(std::move(t),o,e);}
    if(r.present()){auto t=cu::BearerToken(r.text());auto e=required(r.time());auto o=r.time();u.remote_play.emplace(std::move(t),e,o);}
    if(r.present()){auto t=cu::RemotePlayRefreshToken(r.text());auto o=r.time();auto e=r.time();u.remote_play_refresh.emplace(std::move(t),o,e);}
    if(r.present()){auto c=std::string(r.text());auto l=std::string(r.text());u.region.emplace(std::move(c),std::move(l));}
    auto device=r.text();if(!device.empty())u.device.emplace(required(cu::DeviceId::parse(device)));
    u.npsso_obtained_at=r.time();u.npsso_expires_at=r.time();
    cu::AccountContext::Stated context;auto country=r.text();if(!country.empty())context.legal_country=country;
    auto locale=r.text();if(!locale.empty())context.locale=locale;auto age=r.num();if(age!=999)context.age=static_cast<int64_t>(age);
    auto child=r.count(2);if(child!=2)context.is_child=(child==1);context.issued_at=r.time();u.context=cu::AccountContext::stating(context);return u;
}
class Store {
    XspPsCallbacks cb_;
    std::mutex mutex_;
    std::vector<cu::SavedSignIn> users_;
    std::vector<cc::SavedConsole> consoles_;
    std::vector<cc::SavedPairing> pairings_;
    bool persist() {
        Writer w;w.text("XSP-PS-STORE-1");w.num(users_.size());for(const auto& u:users_)write_user(w,u);
        w.num(consoles_.size());for(const auto& c:consoles_){w.text(c.hardware_id.text());w.num(static_cast<uint64_t>(c.firmware.family()));w.text(c.name.text());w.num(static_cast<uint64_t>(c.name.source()));w.text(c.last_address?c.last_address->text():"");}
        w.num(pairings_.size());for(const auto& p:pairings_){w.num(p.account.value());w.text(p.console.text());w.text(hex(p.keys.registration_key()));w.text(hex(p.keys.remote_play_key()));w.num(p.keys.key_type());w.text(p.device_uid?p.device_uid->text():"");}
        return cb_.save(cb_.user,reinterpret_cast<const uint8_t*>(w.bytes.data()),w.bytes.size())!=0;
    }
public:
    explicit Store(XspPsCallbacks cb,std::span<const std::byte> blob):cb_(cb) {
        if(blob.empty())return;Reader r{blob};if(r.text()!="XSP-PS-STORE-1")throw std::runtime_error("store version");
        for(auto n=r.count(16);n;--n)users_.push_back(read_user(r));
        for(auto n=r.count(256);n;--n){auto id=required(cc::HardwareId::parse(r.text()));auto fw=cc::Firmware(static_cast<cc::Firmware::Family>(r.count(3)));auto text=std::string(r.text());auto source=static_cast<cc::ConsoleName::Source>(r.count(4));auto name=source==cc::ConsoleName::Source::generation?cc::ConsoleName::of(fw.generation()):required(cc::ConsoleName::create(std::move(text),source));auto addr=r.text();std::optional<cc::Host> host;if(!addr.empty()){auto h=cc::Host::create(addr,fw.generation());if(!h)throw std::runtime_error("stored host");host=std::move(*h);}consoles_.push_back({id,fw,std::move(name),std::move(host)});}
        for(auto n=r.count(256);n;--n){auto a=ck::AccountId(r.num());auto id=required(cc::HardwareId::parse(r.text()));auto reg=unhex<cc::PairingKeys::registration_key_size>(r.text());auto key=unhex<cc::PairingKeys::remote_play_key_size>(r.text());auto type=static_cast<uint32_t>(r.num());auto keys=required(cc::PairingKeys::create(reg,key,type));SecureZeroMemory(reg.data(),reg.size());SecureZeroMemory(key.data(),key.size());auto uid=r.text();std::optional<cc::DeviceUid> device;if(!uid.empty())device=required(cc::DeviceUid::parse(uid));pairings_.push_back({a,id,std::move(keys),device});}
        if(r.at!=blob.size())throw std::runtime_error("trailing stored data");
    }
    class Users final:public cu::CredentialStore {
        Store& s;
    public:
        explicit Users(Store& store):s(store){}
        auto load_saved_users()->ck::Expected<std::vector<cu::SavedSignIn>,Error> override {std::lock_guard l(s.mutex_);std::vector<cu::SavedSignIn> out;for(const auto& u:s.users_)out.push_back(u.clone());return out;}
        auto load_home_users()->ck::Expected<std::vector<cu::SavedHomeUser>,Error> override {return std::vector<cu::SavedHomeUser>{};}
        auto save(const cu::SavedHomeUser&)->ck::Expected<void,Error> override {return ck::unexpected(Error::unavailable);}
        auto save(const cu::SavedSignIn& u)->ck::Expected<void,Error> override {
            std::lock_guard l(s.mutex_);auto it=std::find_if(s.users_.begin(),s.users_.end(),[&](const auto& v){return v.account==u.account;});
            if(it==s.users_.end()){s.users_.push_back(u.clone());if(s.persist())return {};s.users_.pop_back();}
            else {auto old=it->clone();*it=u.clone();if(s.persist())return {};*it=std::move(old);}return ck::unexpected(Error::unavailable);
        }
        auto remove(ck::AccountId a)->ck::Expected<void,Error> override {std::lock_guard l(s.mutex_);auto it=std::find_if(s.users_.begin(),s.users_.end(),[&](const auto& u){return u.account==a;});if(it==s.users_.end())return {};auto old=it->clone();s.users_.erase(it);if(s.persist())return {};s.users_.push_back(std::move(old));return ck::unexpected(Error::unavailable);}
    } users{*this};
    class Consoles final:public cc::ConsoleStore {
        Store& s;
    public:
        explicit Consoles(Store& store):s(store){}
        auto load_saved_consoles()->ck::Expected<Saved,Error> override {std::lock_guard l(s.mutex_);Saved out{s.consoles_,{}};for(const auto& p:s.pairings_)out.pairings.push_back(p.clone());return out;}
        auto save(const cc::SavedConsole& c)->ck::Expected<void,Error> override {std::lock_guard l(s.mutex_);auto old=s.consoles_;auto it=std::find_if(s.consoles_.begin(),s.consoles_.end(),[&](const auto& v){return v.hardware_id==c.hardware_id;});if(it==s.consoles_.end())s.consoles_.push_back(c);else *it=c;if(s.persist())return {};s.consoles_=std::move(old);return ck::unexpected(Error::unavailable);}
        auto save(const cc::SavedPairing& p)->ck::Expected<void,Error> override {std::lock_guard l(s.mutex_);auto it=std::find_if(s.pairings_.begin(),s.pairings_.end(),[&](const auto& v){return v.account==p.account&&v.console==p.console;});if(it==s.pairings_.end()){s.pairings_.push_back(p.clone());if(s.persist())return {};s.pairings_.pop_back();}else{auto old=it->clone();*it=p.clone();if(s.persist())return {};*it=std::move(old);}return ck::unexpected(Error::unavailable);}
        auto remove_pairing(ck::AccountId a,cc::HardwareId c)->ck::Expected<void,Error> override {return remove_matching([&](const auto& p){return p.account==a&&p.console==c;},{});}
        auto remove_console(cc::HardwareId c)->ck::Expected<void,Error> override {return remove_matching([&](const auto& p){return p.console==c;},c);}
    private:
        template<class F> auto remove_matching(F predicate,std::optional<cc::HardwareId> console)->ck::Expected<void,Error> {
            std::lock_guard l(s.mutex_);auto oldc=s.consoles_;std::vector<cc::SavedPairing> oldp;for(const auto& p:s.pairings_)oldp.push_back(p.clone());
            std::erase_if(s.pairings_,predicate);if(console)std::erase_if(s.consoles_,[&](const auto& c){return c.hardware_id==*console;});if(s.persist())return {};s.consoles_=std::move(oldc);s.pairings_=std::move(oldp);return ck::unexpected(Error::unavailable);
        }
    } consoles{*this};
};
} // namespace xsp
