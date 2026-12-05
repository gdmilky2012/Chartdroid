#include <Geode/Geode.hpp>
#include <algorithm>
#include <vector>
#include "imageplus_events.hpp" // ImagePlus v1.1.1 header (MIT), copied locally
#include <Geode/utils/cocos.hpp>
#include <Geode/utils/string.hpp>
#include <Geode/loader/GameEvent.hpp>
#include <Geode/loader/SettingV3.hpp>
#include <Geode/modify/CCTouchDispatcher.hpp>
#include <set>
#include <limits>
#include <Geode/modify/CCScheduler.hpp>

using namespace geode::prelude;

auto playSFX = true;
auto useGif = false;

// ---- on-screen tomato button (phones) -------------------------------------
// Tap the button once: "tomato mode" is on (the tomato turns darker).
// While it is on, every tap on the screen throws a tomato at that spot.
// Tap the button again: it goes back to normal and taps work as usual.
static CCSprite* g_button = nullptr;
static bool g_active = false;

// press / drag state of the button
static int g_touchId = -1;        // id of the finger that is on the button, -1 = none
static bool g_dragging = false;   // true after holding the button long enough
static float g_baseScale = 1.f;
static bool g_inLevel = false;   // true while a level or the editor is open

// hold-to-spam state: while tomato mode is on and a finger is held on the screen,
// tomatoes keep being thrown at the finger position
static int g_spamTouchId = -1;
static CCPoint g_spamPos = {0.f, 0.f};
static float g_spamTimer = 0.f;
static bool g_holdSpam = true;
static float g_spamInterval = 0.3f;
constexpr int HOLD_ACTION_TAG = 9001;
constexpr float HOLD_TIME = 0.4f; // seconds to hold before the button can be moved

static void applyButton() {
    if (!g_button) return;
    auto mod = Mod::get();
    bool show = mod->getSettingValue<bool>("show-button");
    bool hideInLevel = mod->getSettingValue<bool>("hide-in-level") && g_inLevel;
    bool visible = show && !hideInLevel;
    g_button->setVisible(visible);
    if (!visible) {
        g_button->stopActionByTag(HOLD_ACTION_TAG);
        g_active = false;
        g_touchId = -1;
        g_dragging = false;
        g_spamTouchId = -1;
    }

    auto win = CCDirector::sharedDirector()->getWinSize();
    float x = static_cast<float>(mod->getSettingValue<double>("button-x")) / 100.f * win.width;
    float y = static_cast<float>(mod->getSettingValue<double>("button-y")) / 100.f * win.height;
    g_button->setPosition({x, y});

    float size = static_cast<float>(mod->getSettingValue<double>("button-size"));
    float w = g_button->getContentSize().width;
    if (w > 0.f) g_baseScale = size / w;
    g_button->setScale(g_baseScale);

    if (g_active) {
        g_button->setColor({70, 70, 70}); // darker = on
        g_button->setOpacity(230);
    } else {
        g_button->setColor({255, 255, 255});
        g_button->setOpacity(140); // semi-transparent = off
    }
}

static void moveButtonTo(CCPoint p) {
    if (!g_button) return;
    auto win = CCDirector::sharedDirector()->getWinSize();
    p.x = std::clamp(p.x, 0.f, win.width);
    p.y = std::clamp(p.y, 0.f, win.height);
    g_button->setPosition(p);
}

static void startPress(CCTouch* touch) {
    g_touchId = touch->getID();
    g_dragging = false;
    g_button->stopActionByTag(HOLD_ACTION_TAG);
    auto action = CCSequence::create(
        CCDelayTime::create(HOLD_TIME),
        CallFuncExt::create([]() {
            if (g_touchId != -1 && g_button) {
                g_dragging = true; // held long enough: the button can be moved now
                g_button->setScale(g_baseScale * 1.25f);
                g_button->setOpacity(255);
            }
        }),
        nullptr
    );
    action->setTag(HOLD_ACTION_TAG);
    g_button->runAction(action);
}

static void finishPress(bool released) {
    if (g_button) g_button->stopActionByTag(HOLD_ACTION_TAG);
    bool wasDragging = g_dragging;
    g_touchId = -1;
    g_dragging = false;
    if (!g_button) return;

    if (wasDragging) {
        // save the new position (as % of the screen) in the settings
        auto win = CCDirector::sharedDirector()->getWinSize();
        auto pos = g_button->getPosition();
        auto mod = Mod::get();
        if (win.width > 0.f && win.height > 0.f) {
            mod->setSettingValue<double>("button-x", pos.x / win.width * 100.0);
            mod->setSettingValue<double>("button-y", pos.y / win.height * 100.0);
        }
        applyButton();
    } else if (released) {
        // a short tap: switch tomato mode on/off
        g_active = !g_active;
        if (!g_active) g_spamTouchId = -1;
        applyButton();
    } else {
        applyButton();
    }
}

static bool touchOnButton(CCTouch* touch) {
    if (!g_button || !g_button->isVisible() || !g_button->getParent()) return false;
    auto local = g_button->getParent()->convertToNodeSpace(touch->getLocation());
    float radius = g_button->getContentSize().width * g_button->getScale() / 2.f + 8.f;
    return ccpDistance(local, g_button->getPosition()) <= radius;
}

// ---- throwing --------------------------------------------------------------
// The pause menu pauses the game's effects group, so an effect started with
// playEffect() stays silent there. Play the splat on the master group instead.
static void playSplat() {
    if (!playSFX) return;
    auto engine = FMODAudioEngine::get();
    if (!engine) return;

    static FMOD::Sound* s_sound = nullptr;
    if (!s_sound && engine->m_system) {
        auto path = CCFileUtils::sharedFileUtils()->fullPathForFilename("splat.mp3"_spr, false);
        engine->m_system->createSound(std::string(path).c_str(), FMOD_DEFAULT, nullptr, &s_sound);
    }
    if (s_sound) {
        FMOD::Channel* channel = nullptr;
        engine->m_system->playSound(s_sound, nullptr, false, &channel);
        if (channel) channel->setVolume(engine->m_sfxVolume);
        return;
    }
    engine->playEffect("splat.mp3"_spr);
}

// Geode 6 no longer allows getSettingValue<std::filesystem::path>, and the
// value of a file setting is an asp::fs::Path now. Read it through the setting
// object and turn it into a plain string (works with whichever accessor exists).
template <class P>
static std::string pathToStr(P const& p) {
    if constexpr (requires { p.string(); }) {
        return p.string();
    } else if constexpr (requires { p.toString(); }) {
        return p.toString();
    } else if constexpr (requires { p.c_str(); }) {
        return std::string(p.c_str());
    } else {
        return fmt::format("{}", p);
    }
}

static std::string getPathSetting(char const* key) {
    auto setting = Mod::get()->getSetting(key);
    if (auto file = geode::cast::typeinfo_pointer_cast<FileSettingV3>(setting)) {
        return pathToStr(file->getValue());
    }
    return {};
}

static void throwTomato(CCPoint pos) {
    auto overlayManager = OverlayManager::get();
    auto director = CCDirector::sharedDirector();
    auto scene = director->getRunningScene();
    if (!scene) return;

    auto cTomatoImage = getPathSetting("ctomatoimage");
    // size of the thrown tomato, multiplies every scale below
    float sizeMul = static_cast<float>(Mod::get()->getSettingValue<double>("tomato-size"));
    // how long the tomato stays after it landed, and how long it takes to fade out
    float stayTime = static_cast<float>(Mod::get()->getSettingValue<double>("stay-time"));
    float fadeTime = static_cast<float>(Mod::get()->getSettingValue<double>("fade-time"));

    if (!useGif || cTomatoImage.empty()) {
        auto tomatoThrow = CCSprite::create("tomatothrow.webp"_spr);
        if (!tomatoThrow) {
            log::error("failed to load gif");
            return;
        }

        auto tomato = imgp::AnimatedSprite::from(tomatoThrow);
        tomato->setScale(2.0f * sizeMul);
        overlayManager->addChild(tomato);
        tomato->setZOrder(10);
        tomato->setPosition(pos);

        tomato->setForceLoop(false);
        tomato->setCurrentFrame(0);
        tomato->play();

        tomato->runAction(CCSequence::create(
            CCDelayTime::create(0.47f),
            CallFuncExt::create([]() {
                playSplat();
            }),
            CCDelayTime::create(0.3f),
            CallFuncExt::create([tomato]() {
                tomato->pause();
                tomato->unscheduleUpdate();
            }),
            CCDelayTime::create(stayTime),
            CCFadeOut::create(fadeTime),
            CCRemoveSelf::create(),
            nullptr
        ));

        return;
    } else {
        auto pathStr = cTomatoImage;
        auto tomato = CCSprite::create(pathStr.c_str());

        if (!tomato) {
            log::error("failed to load custom tomato image");
            return;
        }

        auto ctScale = Mod::get()->getSettingValue<double>("ctomatoscale") * sizeMul;
        auto endScale = Mod::get()->getSettingValue<double>("ctomatoendingscale") * sizeMul;

        auto winSize = director->getWinSize();
        CCPoint startPos = ccp(winSize.width / 2.f, -tomato->getContentSize().height);

        tomato->setPosition(startPos);
        tomato->setScale(static_cast<float>(ctScale));
        overlayManager->addChild(tomato);
        tomato->setZOrder(10);

        float totalTime = 0.35f;
        float peakScale = static_cast<float>(ctScale) * 1.3f;

        auto move = CCEaseSineOut::create(CCMoveTo::create(totalTime, pos));
        auto scaleSeq = CCSequence::create(
            CCEaseSineOut::create(CCScaleTo::create(totalTime / 2.0f, peakScale)),
            CCEaseSineIn::create(CCScaleTo::create(totalTime / 2.0f, static_cast<float>(endScale))),
            nullptr
        );

        tomato->runAction(CCSequence::create(
            CCSpawn::create(move, scaleSeq, nullptr),
            CallFuncExt::create([tomato, sizeMul]() {
                playSplat();

                auto splatPath = getPathSetting("ctomatosplatimage");
                auto splatScale = Mod::get()->getSettingValue<double>("ctomatosplatscale");
                auto splatPathStr = splatPath;
                auto texture = CCTextureCache::sharedTextureCache()->addImage(splatPathStr.c_str(), false);

                if (texture) {
                    tomato->setTexture(texture);
                    tomato->setTextureRect({0, 0, texture->getContentSize().width, texture->getContentSize().height});
                }
                tomato->setScale(static_cast<float>(splatScale) * sizeMul);
            }),
            CCDelayTime::create(stayTime),
            CCFadeOut::create(fadeTime),
            CCRemoveSelf::create(),
            nullptr
        ));
    }
}

$on_mod(Loaded) {
    auto mod = Mod::get();

    playSFX = mod->getSettingValue<bool>("playsound");
    listenForSettingChanges<bool>("playsound", [](bool value) {
        playSFX = value;
    }, mod);

    useGif = mod->getSettingValue<bool>("customimages");
    listenForSettingChanges<bool>("customimages", [](bool value) {
        useGif = value;
    }, mod);

    listenForSettingChanges<bool>("show-button", [](bool) { applyButton(); }, mod);
    listenForSettingChanges<bool>("hide-in-level", [](bool) { applyButton(); }, mod);

    g_holdSpam = mod->getSettingValue<bool>("hold-spam");
    listenForSettingChanges<bool>("hold-spam", [](bool value) {
        g_holdSpam = value;
        if (!value) g_spamTouchId = -1;
    }, mod);

    g_spamInterval = static_cast<float>(mod->getSettingValue<double>("spam-interval"));
    listenForSettingChanges<double>("spam-interval", [](double value) {
        g_spamInterval = std::max(0.05f, static_cast<float>(value));
    }, mod);
    listenForSettingChanges<double>("button-x", [](double) { applyButton(); }, mod);
    listenForSettingChanges<double>("button-y", [](double) { applyButton(); }, mod);
    listenForSettingChanges<double>("button-size", [](double) { applyButton(); }, mod);
}

$on_game(Loaded) {
#ifdef GEODE_IS_DESKTOP
    listenForKeybindSettingPresses("throw-keybind", [](Keybind const& keybind, bool down, bool repeat, double time) {
        if (down) {
            throwTomato(geode::cocos::getMousePos());
        }
    });
#endif

#ifdef GEODE_IS_MOBILE
    auto sprite = CCSprite::create("testtomato.png"_spr);
    if (!sprite) {
        log::error("failed to load the tomato button image");
        return;
    }
    g_button = sprite;
    OverlayManager::get()->addChild(g_button);
    g_button->setZOrder(100);
    applyButton();
#endif
}

#ifdef GEODE_IS_MOBILE
// Watches whether a level / the editor is open (for the "hide in levels" setting)
class $modify(TomatoScheduler, CCScheduler) {
    void update(float dt) {
        CCScheduler::update(dt);

        // keep throwing tomatoes while a finger is held on the screen
        if (g_spamTouchId != -1) {
            if (!g_active || !g_button || !g_button->isVisible()) {
                g_spamTouchId = -1;
            } else {
                g_spamTimer += dt;
                if (g_spamTimer >= g_spamInterval) {
                    g_spamTimer = 0.f;
                    throwTomato(g_spamPos);
                }
            }
        }

        if (g_button) {
            bool inLevel = PlayLayer::get() != nullptr || LevelEditorLayer::get() != nullptr;
            if (inLevel != g_inLevel) {
                g_inLevel = inLevel;
                applyButton();
            }
        }
    }
};
#endif

#ifdef GEODE_IS_MOBILE
// ids of fingers whose touch was taken by a throw: their move/end events are
// also taken (nobody else may see any part of a throwing touch)
static std::set<int> g_eatenTouches;

class $modify(TomatoTouchDispatcher, CCTouchDispatcher) {
    static void onModify(auto& self) {
        // the smallest possible number: runs before every other mod (Keyboard
        // Keybind overlays, zCb Live, QOLMod...). While the throw mode is on, no
        // other button can get a touch, only tomatoes are thrown.
        (void)self.setHookPriority("cocos2d::CCTouchDispatcher::touches",
                                   static_cast<int32_t>(std::numeric_limits<int32_t>::min()));
    }

    void touches(CCSet* set, CCEvent* event, unsigned int type) {
        // type: 0 = began, 1 = moved, 2 = ended, 3 = cancelled
        if (set && g_button && g_button->isVisible()) {
            std::vector<CCTouch*> consumed;

            for (CCSetIterator it = set->begin(); it != set->end(); ++it) {
                auto touch = static_cast<CCTouch*>(*it);
                if (!touch) continue;

                if (type == 0) {
                    if (g_touchId == -1 && touchOnButton(touch)) {
                        startPress(touch);
                        consumed.push_back(touch);
                    } else if (g_active) {
                        throwTomato(touch->getLocation());
                        consumed.push_back(touch);
                        g_eatenTouches.insert(touch->getID());
                        if (g_holdSpam && g_spamTouchId == -1) {
                            g_spamTouchId = touch->getID();
                            g_spamPos = touch->getLocation();
                            g_spamTimer = 0.f;
                        }
                    }
                } else if (g_eatenTouches.count(touch->getID()) &&
                           !(g_spamTouchId != -1 && touch->getID() == g_spamTouchId) &&
                           !(g_touchId != -1 && touch->getID() == g_touchId)) {
                    consumed.push_back(touch);
                    if (type >= 2) g_eatenTouches.erase(touch->getID());
                } else if (g_spamTouchId != -1 && touch->getID() == g_spamTouchId) {
                    consumed.push_back(touch);
                    if (type >= 2) g_eatenTouches.erase(touch->getID());
                    if (type == 1) {
                        g_spamPos = touch->getLocation();
                    } else {
                        g_spamTouchId = -1; // finger lifted
                    }
                } else if (g_touchId != -1 && touch->getID() == g_touchId) {
                    consumed.push_back(touch);
                    if (type == 1) {
                        if (g_dragging) moveButtonTo(touch->getLocation());
                    } else {
                        bool released = type == 2 && touchOnButton(touch);
                        finishPress(released);
                    }
                }
            }

            for (auto touch : consumed) {
                set->removeObject(touch);
            }
            if (!consumed.empty() && set->count() == 0) {
                return; // the game never sees these touches
            }
        }

        CCTouchDispatcher::touches(set, event, type);
    }
};
#endif
