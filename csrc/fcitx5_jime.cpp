#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <vector>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/key.h>
#include <fcitx-utils/utf8.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addoninstance.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputcontextproperty.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/inputmethodentry.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx/surroundingtext.h>
#include <fcitx/text.h>

extern "C" {
struct JimeSession;

JimeSession *jime_session_new();
void jime_session_free(JimeSession *ptr);
void jime_session_reset(JimeSession *ptr);
void jime_session_set_context(JimeSession *ptr, const char *text);
bool jime_session_process_key(JimeSession *ptr, uint32_t keysym, uint32_t mods);
bool jime_session_select_candidate(JimeSession *ptr, size_t idx);
const char *jime_session_flush(JimeSession *ptr);
const char *jime_session_committed(const JimeSession *ptr);
size_t jime_session_preedit_count(const JimeSession *ptr);
const char *jime_session_preedit_text(const JimeSession *ptr, size_t idx);
bool jime_session_preedit_highlighted(const JimeSession *ptr, size_t idx);
size_t jime_session_candidate_count(const JimeSession *ptr);
const char *jime_session_candidate_surface(const JimeSession *ptr, size_t idx);
const char *jime_session_candidate_label(const JimeSession *ptr, size_t idx);
size_t jime_session_selected_candidate(const JimeSession *ptr);
}

namespace {

class JimeEngine;

class JimeCandidateWord : public fcitx::CandidateWord {
public:
    JimeCandidateWord(JimeEngine *engine, std::string surface, std::string comment_str, size_t idx)
        : fcitx::CandidateWord(fcitx::Text(std::move(surface))), engine_(engine), idx_(idx) {
        if (!comment_str.empty()) {
            setComment(fcitx::Text(std::move(comment_str)));
        }
    }

    void select(fcitx::InputContext *inputContext) const override;

private:
    JimeEngine *engine_;
    size_t idx_;
};

class JimeState : public fcitx::InputContextProperty {
public:
    explicit JimeState(JimeEngine *engine)
        : engine_(engine), session_(jime_session_new()) {}

    ~JimeState() override {
        if (session_) {
            jime_session_free(session_);
            session_ = nullptr;
        }
    }

    JimeSession *session() const { return session_; }

    void reset(fcitx::InputContext *ic) {
        jime_session_reset(session_);
        updateUI(ic);
    }

    void updateUI(fcitx::InputContext *ic);

private:
    JimeEngine *engine_;
    JimeSession *session_;
};

class JimeEngine : public fcitx::InputMethodEngine {
public:
    explicit JimeEngine(fcitx::Instance *instance)
        : instance_(instance),
          factory_([this](fcitx::InputContext &) { return new JimeState(this); }) {
        instance_->inputContextManager().registerProperty("jimeState", &factory_);
    }

    std::vector<fcitx::InputMethodEntry> listInputMethods() override {
        std::vector<fcitx::InputMethodEntry> list;
        fcitx::InputMethodEntry entry("jime", "JIME", "ja", "jime");
        entry.setNativeName("JIME");
        entry.setIcon("input-keyboard");
        entry.setLabel("あ");
        list.push_back(std::move(entry));
        return list;
    }

    void keyEvent(const fcitx::InputMethodEntry &entry, fcitx::KeyEvent &keyEvent) override {
        FCITX_UNUSED(entry);
        if (keyEvent.isRelease()) {
            return;
        }

        auto *ic = keyEvent.inputContext();
        if (isPrivateField(ic)) {
            return;
        }
        auto *state = ic->propertyFor(&factory_);
        uint32_t sym = static_cast<uint32_t>(keyEvent.key().sym());
        uint32_t mods = static_cast<uint32_t>(keyEvent.key().states());

        // Where the app doesn't report it, the session keeps what it saw typed.
        std::string before;
        if (textBeforeCursor(ic, before)) {
            jime_session_set_context(state->session(), before.c_str());
        }

        if (jime_session_process_key(state->session(), sym, mods)) {
            keyEvent.filterAndAccept();
            const char *committed = jime_session_committed(state->session());
            if (committed && committed[0] != '\0') {
                ic->commitString(committed);
            }
            state->updateUI(ic);
        }
    }

    void reset(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override {
        FCITX_UNUSED(entry);
        auto *ic = event.inputContext();
        auto *state = ic->propertyFor(&factory_);
        state->reset(ic);
    }

    void deactivate(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override {
        if (event.type() == fcitx::EventType::InputContextSwitchInputMethod) {
            auto *ic = event.inputContext();
            auto *state = ic->propertyFor(&factory_);
            const char *flushed = jime_session_flush(state->session());
            if (flushed && flushed[0] != '\0') {
                ic->commitString(flushed);
            }
        }
        reset(entry, event);
    }

    void selectCandidate(fcitx::InputContext *ic, size_t idx) {
        auto *state = ic->propertyFor(&factory_);
        if (jime_session_select_candidate(state->session(), idx)) {
            const char *committed = jime_session_committed(state->session());
            if (committed && committed[0] != '\0') {
                ic->commitString(committed);
            }
            state->updateUI(ic);
        }
    }

private:
    /// The last kMaxContext characters before the cursor (or before the selection), when
    /// the app reports its text. False when it doesn't, or the text isn't valid UTF-8.
    static bool textBeforeCursor(fcitx::InputContext *ic, std::string &out) {
        constexpr unsigned int kMaxContext = 64;
        if (!ic->capabilityFlags().test(fcitx::CapabilityFlag::SurroundingText)) {
            return false;
        }
        const auto &surrounding = ic->surroundingText();
        if (!surrounding.isValid()) {
            return false;
        }
        const std::string &text = surrounding.text();
        const size_t length = fcitx::utf8::lengthValidated(text);
        const unsigned int end = std::min(surrounding.cursor(), surrounding.anchor());
        if (length == fcitx::utf8::INVALID_LENGTH || end > length) {
            return false;
        }
        const unsigned int start = end > kMaxContext ? end - kMaxContext : 0;
        const auto from = fcitx::utf8::ncharByteLength(text.begin(), start);
        const auto to = fcitx::utf8::ncharByteLength(text.begin(), end);
        out.assign(text, static_cast<size_t>(from), static_cast<size_t>(to - from));
        return true;
    }

    static bool isPrivateField(fcitx::InputContext *ic) {
        constexpr auto sensitive = static_cast<fcitx::CapabilityFlag>(1ULL << 36);
        const auto flags = ic->capabilityFlags();
        return flags.test(fcitx::CapabilityFlag::Password) || flags.test(sensitive);
    }

    fcitx::Instance *instance_;
    fcitx::LambdaInputContextPropertyFactory<JimeState> factory_;
};

void JimeCandidateWord::select(fcitx::InputContext *inputContext) const {
    engine_->selectCandidate(inputContext, idx_);
}

void JimeState::updateUI(fcitx::InputContext *ic) {
    auto &panel = ic->inputPanel();
    panel.reset();

    size_t pre_count = jime_session_preedit_count(session_);
    if (pre_count > 0) {
        fcitx::Text preedit;
        int cursor_pos = 0;
        bool cursor_set = false;
        int offset = 0;

        for (size_t i = 0; i < pre_count; ++i) {
            const char *txt = jime_session_preedit_text(session_, i);
            if (!txt) {
                continue;
            }
            std::string seg_str(txt);
            bool hl = jime_session_preedit_highlighted(session_, i);
            fcitx::TextFormatFlags flags = fcitx::TextFormatFlag::Underline;
            if (hl) {
                flags |= fcitx::TextFormatFlag::HighLight;
                if (!cursor_set) {
                    cursor_pos = offset;
                    cursor_set = true;
                }
            }
            preedit.append(seg_str, flags);
            offset += static_cast<int>(seg_str.size());
        }
        if (!cursor_set) {
            cursor_pos = offset;
        }
        preedit.setCursor(cursor_pos);

        if (ic->capabilityFlags().test(fcitx::CapabilityFlag::Preedit)) {
            panel.setClientPreedit(preedit);
        } else {
            panel.setPreedit(preedit);
        }
    }

    size_t cand_count = jime_session_candidate_count(session_);
    if (cand_count > 0) {
        auto cand_list = std::make_unique<fcitx::CommonCandidateList>();
        cand_list->setPageSize(9);
        cand_list->setLayoutHint(fcitx::CandidateLayoutHint::Vertical);

        fcitx::KeyList selection_keys;
        for (int i = 1; i <= 9; ++i) {
            selection_keys.emplace_back(static_cast<fcitx::KeySym>(FcitxKey_1 + i - 1));
        }
        cand_list->setSelectionKey(selection_keys);

        for (size_t i = 0; i < cand_count; ++i) {
            const char *surf = jime_session_candidate_surface(session_, i);
            const char *lbl = jime_session_candidate_label(session_, i);
            cand_list->append(std::make_unique<JimeCandidateWord>(
                engine_,
                surf ? surf : "",
                lbl ? lbl : "",
                i));
        }

        size_t sel = jime_session_selected_candidate(session_);
        if (sel < cand_count) {
            cand_list->setGlobalCursorIndex(static_cast<int>(sel));
            cand_list->setPage(static_cast<int>(sel) / 9);
        }

        panel.setCandidateList(std::move(cand_list));
    }

    ic->updatePreedit();
    ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
}

class JimeFactory : public fcitx::AddonFactory {
public:
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new JimeEngine(manager->instance());
    }
};

}

#ifdef FCITX_ADDON_FACTORY_V2_BACKWARDS
FCITX_ADDON_FACTORY_V2_BACKWARDS(jime, JimeFactory);
#else
FCITX_ADDON_FACTORY(JimeFactory);
#endif
