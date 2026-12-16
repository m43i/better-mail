#include "utf8_strings.h"
#include "document_container.h"
#include "line_break.h"

void litehtml::document_container::split_text(const char* text, const std::function<void(const char*)>& on_word, const std::function<void(const char*)>& on_space)
{
	std::u32string str;
	std::u32string str_in = (const char32_t*)utf8_to_utf32(text);
	for (auto c : str_in)
	{
		if (c <= ' ' && (c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\f'))
		{
			if (!str.empty())
			{
				on_word(utf32_to_utf8(str));
				str.clear();
			}
			str += c;
			on_space(utf32_to_utf8(str));
			str.clear();
		}
		// Better Mail: a word ends wherever a browser can end the line, not only at spaces.
		else if (!str.empty() && can_break_between(str.size() > 1 ? str[str.size() - 2] : 0, str.back(), c))
		{
			on_word(utf32_to_utf8(str));
			str.clear();
			str += c;
		}
		else
		{
			str += c;
		}
	}
	if (!str.empty())
	{
		on_word(utf32_to_utf8(str));
	}
}
