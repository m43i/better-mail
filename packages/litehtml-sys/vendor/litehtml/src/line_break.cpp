#include "line_break.h"

namespace
{
	bool is_one(char32_t c, const char* set)
	{
		for(; *set; set++)
		{
			if((char32_t) *set == c) return true;
		}
		return false;
	}

	bool is_alphanumeric(char32_t c)
	{
		return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c >= 0xC0;
	}

	// Characters of scripts and emoji that stand alone: a line can end on either side.
	bool is_ideographic(char32_t c)
	{
		return (c >= 0x2E80 && c <= 0x2FFF) || (c >= 0x3041 && c <= 0x30FF) || (c >= 0x3105 && c <= 0x4DBF) ||
			(c >= 0x4E00 && c <= 0x9FFF) || (c >= 0xA000 && c <= 0xA4CF) || (c >= 0xAC00 && c <= 0xD7A3) ||
			(c >= 0xF900 && c <= 0xFAFF) || (c >= 0xFF21 && c <= 0xFF3A) || (c >= 0xFF41 && c <= 0xFF5A) ||
			(c >= 0xFF66 && c <= 0xFFDC) || (c >= 0x1F000 && c <= 0x1FAFF) || (c >= 0x20000 && c <= 0x3FFFD);
	}

	// Characters that belong to the one before them.
	bool is_attached(char32_t c)
	{
		return (c >= 0x300 && c <= 0x36F) || c == 0x200D || (c >= 0xFE00 && c <= 0xFE0F) || (c >= 0x1F3FB && c <= 0x1F3FF) ||
			(c >= 0x1F1E6 && c <= 0x1F1FF);
	}

	// Closing punctuation and small kana never start a line.
	bool is_closing(char32_t c)
	{
		return is_one(c, "!),./:;?]}\"'") || c == 0x2019 || c == 0x201C || c == 0x201D || c == 0xBB || c == 0x2026 ||
			c == 0x3001 || c == 0x3002 || c == 0x3005 || c == 0x3009 || c == 0x300B || c == 0x300D || c == 0x300F ||
			c == 0x3011 || c == 0x3015 || c == 0x30FB || c == 0x30FC || c == 0xFF01 || c == 0xFF09 || c == 0xFF0C ||
			c == 0xFF0E || c == 0xFF1A || c == 0xFF1B || c == 0xFF1F;
	}

	bool is_opening(char32_t c)
	{
		return is_one(c, "([{\"'") || c == 0xAB || c == 0x2018 || c == 0x201E || c == 0x201C || c == 0x3008 || c == 0x300A ||
			c == 0x300C || c == 0x300E || c == 0x3010 || c == 0x3014 || c == 0xFF08;
	}

	// No-break spaces and joiners hold their neighbours together.
	bool is_glue(char32_t c)
	{
		return c == 0xA0 || c == 0x202F || c == 0x2007 || c == 0x2060 || c == 0xFEFF || c == 0x2011 || c == 0x200C || c == 0x200D;
	}
}

bool litehtml::can_break_between(char32_t before2, char32_t before, char32_t after)
{
	if(!before || !after || is_attached(after)) return false;
	// Images and inline blocks, which a no-break space does not hold
	constexpr char32_t object = 0xFFFC;
	if(before == object) return after == 0xA0 || !is_glue(after);
	if(after == object) return before == 0xA0 || !is_glue(before);
	if(is_glue(before) || is_glue(after)) return false;
	if(before == 0x200B) return true;
	if(after == 0x200B) return false;
	if(before == '-')
	{
		if(is_one(after, "!$),./:;?]}")) return false;
		// A minus sign stays with its number.
		return !(after >= '0' && after <= '9') || is_alphanumeric(before2);
	}
	if(before == '?') return !is_one(after, "!\"'),./:;?]}");
	if(is_one(before, "!\"#%&)*+,.:;=>\\]|}~") && is_one(after, "(<[{")) return before != '"';
	if(is_closing(after)) return false;
	// En dash, hyphen, ellipsis and the breaking spaces of fixed width.
	if(before == 0x2013 || before == 0x2010 || before == 0x2026 || (before >= 0x2000 && before <= 0x200A) || before == 0x3000) return true;
	if(before == 0x2014 || after == 0x2014) return true;
	if(is_opening(before)) return false;
	return is_ideographic(before) || is_ideographic(after) ||
		(before >= 0x3001 && before <= 0x3002) || (before >= 0xFF01 && before <= 0xFF1F);
}
