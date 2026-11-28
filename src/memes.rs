//! Meme sound packs. Each meme plays like a switch: every key press fires
//! one of its clips. Meme Roulette picks from all of them.

use std::sync::Arc;

use crate::audio::bank::{Bank, Clip};
use crate::audio::decode::decode_mono;

pub struct Meme {
    pub id: &'static str,
    pub name: &'static str,
    pub color: &'static str,
    pub blurb: &'static str,
    clips: &'static [&'static [u8]],
}

macro_rules! clip {
    ($f:literal) => {
        include_bytes!(concat!("../assets/memes/", $f, ".m4a"))
    };
}

pub const MEMES: &[Meme] = &[
    Meme { id: "meme:roulette", name: "Meme Roulette", color: "#FF7A1A", blurb: "Every key is a different meme.", clips: &[] },
    Meme { id: "meme:explosion", name: "Explosion", color: "#E0451B", blurb: "Every keystroke is a war crime.", clips: &[clip!("explosion-1"), clip!("explosion-3")] },
    Meme { id: "meme:bombaclat", name: "Bomboclat", color: "#2F9E44", blurb: "Bomboclaaat, three ways.", clips: &[clip!("bombaclat-1"), clip!("bombaclat-2"), clip!("bombaclat-3")] },
    Meme { id: "meme:huzz", name: "Huzz", color: "#F06AA8", blurb: "Huss. Huss. Huss.", clips: &[clip!("huzz-4"), clip!("huzz-5"), clip!("huzz-6")] },
    Meme { id: "meme:hey", name: "Hey", color: "#FFB703", blurb: "Hey.", clips: &[clip!("hey-1")] },
    Meme { id: "meme:vineboom", name: "Vine Boom", color: "#3B3B3B", blurb: "The dramatic bass drop.", clips: &[clip!("vineboom-1")] },
    Meme { id: "meme:bruh", name: "Bruh", color: "#8A6A55", blurb: "Bruh.", clips: &[clip!("bruh-1")] },
    Meme { id: "meme:metalpipe", name: "Metal Pipe", color: "#9AA3AD", blurb: "It fell. Again.", clips: &[clip!("metalpipe-1")] },
    Meme { id: "meme:oof", name: "Oof", color: "#E8E8E8", blurb: "Classic block-game death.", clips: &[clip!("oof-1")] },
    Meme { id: "meme:airhorn", name: "Airhorn", color: "#F2C230", blurb: "Montage-grade airhorn.", clips: &[clip!("airhorn-1")] },
    Meme { id: "meme:sheesh", name: "Sheesh", color: "#7C5CFF", blurb: "Sheeeeesh.", clips: &[clip!("sheesh-1")] },
    Meme { id: "meme:emotionaldamage", name: "Emotional Damage", color: "#C92A2A", blurb: "Every typo hurts.", clips: &[clip!("emotionaldamage-1")] },
    Meme { id: "meme:amogus", name: "Amogus", color: "#D63333", blurb: "Something is sus.", clips: &[clip!("amogus-1")] },
    Meme { id: "meme:fart", name: "Fart", color: "#7A8B3A", blurb: "Exactly what it says.", clips: &[clip!("fart-1"), clip!("fart-2"), clip!("fart-3")] },
    Meme { id: "meme:xperror", name: "XP Error", color: "#2B6CD3", blurb: "Critical stop, every key.", clips: &[clip!("xperror-1")] },
    Meme { id: "meme:tacobell", name: "Taco Bell", color: "#6741D9", blurb: "Bong.", clips: &[clip!("tacobell-1")] },
    Meme { id: "meme:augh", name: "Augh", color: "#E8A33D", blurb: "Auuuuugh.", clips: &[clip!("augh-1")] },
    Meme { id: "meme:boowomp", name: "Boowomp", color: "#F5D547", blurb: "The sad little womp.", clips: &[clip!("boowomp-1")] },
    Meme { id: "meme:bonk", name: "Bonk", color: "#C08552", blurb: "Straight to jail.", clips: &[clip!("bonk-1")] },
    Meme { id: "meme:animewow", name: "Anime Wow", color: "#FF8FB1", blurb: "Sugoi.", clips: &[clip!("animewow-1")] },
    Meme { id: "meme:owenwow", name: "Owen Wow", color: "#E9C46A", blurb: "Wow.", clips: &[clip!("owenwow-1")] },
    Meme { id: "meme:sadtrombone", name: "Sad Trombone", color: "#B08D57", blurb: "Wah wah wah waaah.", clips: &[clip!("sadtrombone-1")] },
    Meme { id: "meme:dundundun", name: "Dun Dun Dun", color: "#5C2E2E", blurb: "Dramatic reveal.", clips: &[clip!("dundundun-1")] },
    Meme { id: "meme:yeet", name: "Yeet", color: "#38B000", blurb: "Yeet.", clips: &[clip!("yeet-1")] },
    Meme { id: "meme:mariojump", name: "Jump", color: "#E63946", blurb: "Boing, plumber style.", clips: &[clip!("mariojump-1")] },
    Meme { id: "meme:discord", name: "Discord Ping", color: "#5865F2", blurb: "You will check your phone.", clips: &[clip!("discord-1")] },
    Meme { id: "meme:nope", name: "Nope", color: "#B5651D", blurb: "Nope.", clips: &[clip!("nope-1")] },
    Meme { id: "meme:crickets", name: "Crickets", color: "#4F772D", blurb: "Awkward silence.", clips: &[clip!("crickets-1")] },
    Meme { id: "meme:rehehehe", name: "Rehehehe", color: "#9D4EDD", blurb: "The laugh.", clips: &[clip!("rehehehe-1")] },
    Meme { id: "meme:nani", name: "Nani", color: "#D00000", blurb: "Nani?!", clips: &[clip!("nani-1")] },
    Meme { id: "meme:getout", name: "Get Out", color: "#6C757D", blurb: "GET OUT.", clips: &[clip!("getout-1")] },
    Meme { id: "meme:wilhelm", name: "Wilhelm Scream", color: "#8D6E63", blurb: "The scream from every film.", clips: &[clip!("wilhelm-1")] },
    Meme { id: "meme:steve", name: "I Am Steve", color: "#3E8E41", blurb: "I... am Steve.", clips: &[clip!("steve-1")] },
    Meme { id: "meme:fahhh", name: "FAHHH", color: "#FF5400", blurb: "FAHHHHHHH.", clips: &[clip!("fahhh-1"), clip!("fahhh-2")] },
    Meme { id: "meme:phone", name: "Yo Phone", color: "#00B4D8", blurb: "Your phone was ringing.", clips: &[clip!("phone-1")] },
    Meme { id: "meme:rizz", name: "Rizz", color: "#FF66C4", blurb: "W rizz.", clips: &[clip!("rizz-1")] },
    Meme { id: "meme:dexter", name: "Dexter", color: "#1D3557", blurb: "Tonight's the night.", clips: &[clip!("dexter-1")] },
    Meme { id: "meme:buzzer", name: "Wrong Buzzer", color: "#D62828", blurb: "Wrong answer.", clips: &[clip!("buzzer-1")] },
    Meme { id: "meme:applepay", name: "Apple Pay", color: "#2DC653", blurb: "Payment accepted, somehow.", clips: &[clip!("applepay-1")] },
    Meme { id: "meme:spongefail", name: "Sponge Fail", color: "#FFD60A", blurb: "The classic fail tune.", clips: &[clip!("spongefail-1")] },
    Meme { id: "meme:catlaugh", name: "Cat Laugh", color: "#F4A261", blurb: "The cat is laughing at you.", clips: &[clip!("catlaugh-1")] },
    Meme { id: "meme:chicken", name: "Chicken Scream", color: "#E9D8A6", blurb: "A chicken, in a tree, screaming.", clips: &[clip!("chicken-1")] },
    Meme { id: "meme:shutupmom", name: "Shut Up Mom", color: "#9B2226", blurb: "Not now, mom.", clips: &[clip!("shutupmom-1")] },
    Meme { id: "meme:shocked", name: "Shocked", color: "#F72585", blurb: "Gasp.", clips: &[clip!("shocked-1")] },
    Meme { id: "meme:bonecrack", name: "Bone Crack", color: "#EDEDE9", blurb: "Crunch.", clips: &[clip!("bonecrack-1")] },
    Meme { id: "meme:meow", name: "Meow", color: "#CDB4DB", blurb: "M e o w ~", clips: &[clip!("meow-1")] },
    Meme { id: "meme:huhcat", name: "Huh Cat", color: "#ADB5BD", blurb: "Huh?", clips: &[clip!("huhcat-1")] },
    Meme { id: "meme:animeahh", name: "Anime Ahh", color: "#FFAFCC", blurb: "Ahh~", clips: &[clip!("animeahh-1")] },
    Meme { id: "meme:romance", name: "Romance", color: "#E5383B", blurb: "Romanceeeee.", clips: &[clip!("romance-1")] },
    Meme { id: "meme:hussphonk", name: "Huss Phonk", color: "#3C096C", blurb: "Huss huss huss, but phonk.", clips: &[clip!("hussphonk-1")] },
    Meme { id: "meme:undertaker", name: "Undertaker Bell", color: "#4A4E69", blurb: "Bong. He has arrived.", clips: &[clip!("undertaker-1")] },
    Meme { id: "meme:spiderman", name: "Spider Song", color: "#C1121F", blurb: "Does whatever a spider can.", clips: &[clip!("spiderman-1")] },
    Meme { id: "meme:ding", name: "Ding", color: "#FFC300", blurb: "Ding!", clips: &[clip!("ding-1")] },
    Meme { id: "meme:brainfart", name: "Brain Fart", color: "#6A994E", blurb: "A long one.", clips: &[clip!("brainfart-1")] },
    Meme { id: "meme:barkfart", name: "Bark & Fart", color: "#A98467", blurb: "Woof, then the other thing.", clips: &[clip!("barkfart-1")] },
];

pub fn is_meme(id: &str) -> bool {
    id.starts_with("meme:")
}

fn decode(bytes: &[u8]) -> Result<Clip, String> {
    let s = decode_mono(bytes.to_vec(), Some("m4a"))?;
    Ok(Clip { len: s.len(), data: Arc::new(s), start: 0 })
}

pub fn bank(id: &str) -> Result<Bank, String> {
    let meme = MEMES.iter().find(|m| m.id == id).ok_or_else(|| format!("unknown meme {id}"))?;
    let sources: Vec<&[u8]> = if meme.clips.is_empty() {
        MEMES.iter().flat_map(|m| m.clips.iter().copied()).collect()
    } else {
        meme.clips.to_vec()
    };
    let clips = sources.into_iter().map(decode).collect::<Result<Vec<_>, _>>()?;
    Ok(Bank::presses_only(clips))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_meme_decodes() {
        for m in MEMES {
            let b = bank(m.id).unwrap_or_else(|e| panic!("{}: {e}", m.id));
            let mut last = [[usize::MAX; 2]; 3];
            let c = b.pick(crate::audio::bank::KeyClass::Key, false, &mut last, 0.5).expect("a press");
            assert!(c.len > 4000, "{} is too short", m.id);
            assert!(b.pick(crate::audio::bank::KeyClass::Key, true, &mut last, 0.5).is_none(), "memes have no release");
        }
    }
}
