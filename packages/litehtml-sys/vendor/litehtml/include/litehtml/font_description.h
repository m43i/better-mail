#ifndef LITEHTML_FONT_DESCRIPTION
#define LITEHTML_FONT_DESCRIPTION

#include <string>
#include "types.h"
#include "css_length.h"
#include "web_color.h"

namespace litehtml
{
	struct font_description
	{
		std::string				family;	// Font Family
		pixel_t					size = 0;	// Font size
		font_style				style = font_style_normal;	// Font stype, see the enum font_style
		// Better Mail: the shaper needs the letter spacing in CSS pixels.
		pixel_t					letter_spacing = 0;
		int						weight;	// Font weight.
		int						decoration_line = text_decoration_line_none;	// Decoration line. A bitset of flags of the enum text_decoration_line
		css_length				decoration_thickness;	// Decoration line thickness in pixels. See predefined values in enumtext_decoration_thickness
		text_decoration_style	decoration_style = text_decoration_style_solid;	// Decoration line style. See enum text_decoration_style
		web_color				decoration_color = web_color::current_color;	// Decoration line color
		std::string				emphasis_style;	// Text emphasis style
		web_color				emphasis_color = web_color::current_color;	// Text emphasis color
		int						emphasis_position = text_emphasis_position_over;	// Text emphasis position

		std::string	hash() const
		{
			// Better Mail: looked up for every element, so numbers go in as their bytes.
			std::string out = family;
			auto add = [&out](const auto& value)
				{
					out.append(reinterpret_cast<const char*>(&value), sizeof(value));
				};
			add(size);
			add(letter_spacing);
			add(style);
			add(weight);
			add(decoration_line);
			add(decoration_style);
			add(emphasis_position);
			add(decoration_thickness.is_predefined());
			add(decoration_thickness.is_predefined() ? (float)decoration_thickness.predef() : (float)decoration_thickness.val());
			add(decoration_thickness.units());
			for(const auto& color : {decoration_color, emphasis_color})
			{
				add(color.red);
				add(color.green);
				add(color.blue);
				add(color.alpha);
			}
			out += emphasis_style;

			return out;
		}
	};
}

#endif