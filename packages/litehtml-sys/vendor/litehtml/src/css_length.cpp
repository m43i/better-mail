#include "html.h"
#include "css_length.h"
#include <optional>

namespace litehtml
{

// Better Mail: calc() of lengths and percentages. A sum keeps its percentage, its part in em and the
// rest in pixels apart until the sizes they refer to are known.
namespace
{
	struct calc_sum
	{
		double percent = 0;
		double em = 0;
		double px = 0;
		double number = 0;
		bool is_number = true;

		void scale(double by)
		{
			percent *= by;
			em *= by;
			px *= by;
			number *= by;
		}
	};

	std::optional<calc_sum> sum_of(const css_token_vector& tokens, size_t& at);

	std::optional<calc_sum> value_of(const css_token_vector& tokens, size_t& at)
	{
		if(at >= tokens.size()) return {};
		const auto& token = tokens[at++];
		calc_sum ret;
		if(token.type == ROUND_BLOCK || (token.type == CV_FUNCTION && lowcase(token.name) == "calc"))
		{
			size_t inner = 0;
			const auto sum = sum_of(token.value, inner);
			return inner == token.value.size() ? sum : std::nullopt;
		}
		if(token.type == NUMBER)
		{
			ret.number = token.n.number;
			return ret;
		}
		ret.is_number = false;
		if(token.type == PERCENTAGE)
		{
			ret.percent = token.n.number;
			return ret;
		}
		if(token.type != DIMENSION) return {};
		const double value = token.n.number;
		const string unit = lowcase(token.unit);
		if(unit == "px") ret.px = value;
		else if(unit == "em") ret.em = value;
		else if(unit == "rem") ret.px = value * 16;
		else if(unit == "pt") ret.px = value * 96 / 72;
		else if(unit == "in") ret.px = value * 96;
		else if(unit == "cm") ret.px = value * 96 / 2.54;
		else if(unit == "mm") ret.px = value * 96 / 25.4;
		// A letter is laid out as wide as the window, so this is close to a percentage.
		else if(unit == "vw") ret.percent = value;
		else return {};
		return ret;
	}

	std::optional<calc_sum> product_of(const css_token_vector& tokens, size_t& at)
	{
		auto ret = value_of(tokens, at);
		while(ret && at < tokens.size() && is_one_of(tokens[at].ch, '*', '/'))
		{
			const bool divides = tokens[at++].ch == '/';
			const auto by = value_of(tokens, at);
			if(!by || (divides && (!by->is_number || by->number == 0)) || (!by->is_number && !ret->is_number)) return {};
			if(by->is_number)
			{
				ret->scale(divides ? 1 / by->number : by->number);
			} else
			{
				const double factor = ret->number;
				ret = by;
				ret->scale(factor);
			}
		}
		return ret;
	}

	std::optional<calc_sum> sum_of(const css_token_vector& tokens, size_t& at)
	{
		auto ret = product_of(tokens, at);
		while(ret && at < tokens.size() && is_one_of(tokens[at].ch, '+', '-'))
		{
			const int sign = tokens[at++].ch == '-' ? -1 : 1;
			const auto next = product_of(tokens, at);
			if(!next || next->is_number != ret->is_number) return {};
			ret->percent += sign * next->percent;
			ret->em += sign * next->em;
			ret->px += sign * next->px;
			ret->number += sign * next->number;
		}
		return ret;
	}
}

bool css_length::from_calc(const css_token& token, int options)
{
	size_t at = 0;
	const auto sum = sum_of(token.value, at);
	if(!sum || at != token.value.size()) return false;
	if(sum->is_number)
	{
		if(!(options & f_number)) return false;
		set_value((float) sum->number, css_units_none);
		return true;
	}
	if(!(options & f_length) || (sum->percent != 0 && !(options & f_percentage))) return false;
	if(sum->percent != 0) set_value((float) sum->percent, css_units_percentage);
	else set_value(0, css_units_px);
	m_more_px = (float) sum->px;
	m_more_em = (float) sum->em;
	if(sum->percent == 0 && sum->em == 0) set_value((float) sum->px, css_units_px);
	else if(sum->percent == 0)
	{
		set_value((float) sum->em, css_units_em);
		m_more_px = (float) sum->px;
	}
	return true;
}

// Lengths limit a percentage. Without one, the result is known at once.
bool css_length::from_limits(const css_token& token, int options)
{
	const string name = lowcase(token.name);
	std::vector<calc_sum> sums;
	for(size_t at = 0; at < token.value.size(); at++)
	{
		const auto sum = sum_of(token.value, at);
		if(!sum || sum->is_number || (at < token.value.size() && token.value[at].ch != ',')) return false;
		sums.push_back(*sum);
		// The size of the text around is not known here.
		sums.back().px += sums.back().em * 16;
	}
	if(sums.empty() || (name == "clamp") != (sums.size() == 3) || !(options & f_length)) return false;
	if(name == "clamp" && (sums[0].percent != 0 || sums[2].percent != 0)) return false;

	const calc_sum* relative = nullptr;
	double least = std::numeric_limits<float>::lowest();
	double most = std::numeric_limits<float>::max();
	for(size_t i = 0; i < sums.size(); i++)
	{
		const bool is_middle = name == "clamp" && i == 1;
		if(sums[i].percent != 0)
		{
			if(relative || !(options & f_percentage)) return false;
			relative = &sums[i];
		} else if(is_middle) continue;
		else if(name == "max" || (name == "clamp" && i == 0)) least = std::max(least, sums[i].px);
		else most = std::min(most, sums[i].px);
	}
	if(relative)
	{
		set_value((float) relative->percent, css_units_percentage);
		m_more_px = (float) relative->px;
		m_least = (float) least;
		m_most = (float) most;
		return true;
	}
	const double value = name == "clamp" ? std::max(least, std::min(most, sums[1].px)) : name == "max" ? least : most;
	set_value((float) value, css_units_px);
	return true;
}

bool css_length::from_token(const css_token& token, int options, const string& keywords)
{
	*this = css_length();
	if(token.type == CV_FUNCTION)
	{
		const string name = lowcase(token.name);
		if(name == "calc") return from_calc(token, options);
		if(is_one_of(name, "min", "max", "clamp")) return from_limits(token, options);
	}

	if ((options & f_positive) && is_one_of(token.type, NUMBER, DIMENSION, PERCENTAGE) && token.n.number < 0)
		return false;

	if (token.type == IDENT)
	{
		int idx = value_index(lowcase(token.name), keywords);
		if (idx == -1) return false;
		m_predef = idx;
		m_is_predefined = true;
		return true;
	}
	else if (token.type == DIMENSION)
	{
		if (!(options & f_length)) return false;

		int idx = value_index(lowcase(token.unit), css_units_strings);
		// note: 1none and 1\% are invalid
		if (idx == -1 || idx == css_units_none || idx == css_units_percentage)
			return false;
		
		m_value = token.n.number;
		m_units = (css_units)idx;
		m_is_predefined = false;
		return true;
	}
	else if (token.type == PERCENTAGE)
	{
		if (!(options & f_percentage)) return false;

		m_value = token.n.number;
		m_units = css_units_percentage;
		m_is_predefined = false;
		return true;
	}
	else if (token.type == NUMBER)
	{
		// if token is a nonzero number and neither f_number nor f_integer is specified in the options
		if (!(options & (f_number | f_integer)) && token.n.number != 0)
			return false;
		// if token is a zero number and neither of f_number, f_integer or f_length are specified in the options
		if (!(options & (f_number | f_integer | f_length)) && token.n.number == 0)
			return false;
		if ((options & f_integer) && token.n.number_type != css_number_integer)
			return false;
		
		m_value = token.n.number;
		m_units = css_units_none;
		m_is_predefined = false;
		return true;
	}
	return false;
}

string css_length::to_string() const
{
	if(m_is_predefined)
	{
		return "def(" + std::to_string(m_predef) + ")";
	}
	return std::to_string(m_value) + "{" + index_value(m_units, css_units_strings) + "}";
}

css_length css_length::predef_value(int val)
{
	css_length len;
	len.predef(val);
	return len;
}

} // namespace litehtml