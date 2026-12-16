// Better Mail: column widths the way browsers compute them, after CSS Tables 3 and Chromium's
// table layout where the specification leaves a choice.
#include "table.h"
#include "element.h"
#include "render_item.h"
#include "types.h"
#include <algorithm>
#include <cmath>

using namespace litehtml;

namespace
{
	bool is_fixed(const css_length& len)
	{
		return !len.is_predefined() && len.units() != css_units_percentage;
	}

	pixel_t fixed(const css_length& len)
	{
		return is_fixed(len) ? len.val() : 0;
	}

	/**
	 * What one cell asks of the columns it covers.
	 */
	struct cell_width
	{
		pixel_t min = 0;
		pixel_t max = 0;
		std::optional<float> percent;
		pixel_t percent_edges = 0;
		bool is_constrained = false;

		cell_width(render_item& cell, bool is_fixed_layout, bool is_quirks_mode)
		{
			const auto& css = cell.css();
			const pixel_t edges = fixed(css.get_padding().left) + fixed(css.get_padding().right) +
					cell.border_left() + cell.border_right();
			const pixel_t outside = css.get_box_sizing() == box_sizing_border_box ? 0 : edges;
			const auto& width = css.get_width();

			const intrinsic_width content = is_fixed_layout ? intrinsic_width() : cell.content_width();
			min = content.min + edges;
			max = content.max + edges;
			if(!is_fixed_layout && is_fixed(css.get_min_width())) min = std::max(min, css.get_min_width().val() + outside);
			if(is_fixed(width))
			{
				const pixel_t own = std::max(width.val() + outside, edges);
				// https://quirks.spec.whatwg.org/#the-table-cell-nowrap-minimum-width-calculation-quirk
				if(is_quirks_mode && cell.src_el()->get_attr("nowrap")) min = std::max(min, own);
				max = own;
				is_constrained = true;
			} else if(!width.is_predefined() && width.val() >= 0 && width.more_px() == 0)
			{
				percent = std::min(width.val(), 100.f);
				if(is_fixed_layout) percent_edges = outside;
			}
			if(is_fixed(css.get_max_width())) min = std::min(min, css.get_max_width().val() + outside);
			max = std::max(max, min);
			if(is_fixed(css.get_max_width())) max = std::min(max, css.get_max_width().val() + outside);
			// A min-width beyond the max-width wins.
			if(!is_fixed_layout && is_fixed(css.get_min_width()))
			{
				min = std::max(min, css.get_min_width().val() + outside);
				max = std::max(max, min);
			}
		}
	};

	/**
	 * Share `target` out to columns: to each its share in percent first, then up to the width it asks
	 * for, then up to its widest content, then beyond. The guess below the target and the guess above
	 * it are mixed so that the columns fill the target.
	 *
	 * @param grows_constrained whether columns of a given width grow when there are no others
	 */
	std::vector<pixel_t> share_out(pixel_t target, const table_column* begin, const table_column* end, bool grows_constrained)
	{
		const size_t count = end - begin;
		std::vector<pixel_t> widths(count);
		std::vector<pixel_t> as_min(count), as_percent(count), as_specified(count), as_max(count);
		pixel_t sum_min = 0, sum_percent = 0, sum_specified = 0, sum_max = 0;
		pixel_t auto_max = 0, constrained_max = 0;
		float percents = 0;
		int auto_count = 0, constrained_count = 0, percent_count = 0;
		for(size_t i = 0; i < count; i++)
		{
			const auto& column = begin[i];
			as_min[i] = as_percent[i] = as_specified[i] = column.min_width;
			as_max[i] = column.max_width;
			if(column.percent)
			{
				as_percent[i] = as_specified[i] = as_max[i] = std::max(column.min_width, target * *column.percent / 100);
				percents += *column.percent;
				percent_count++;
			} else if(column.is_constrained)
			{
				as_specified[i] = column.max_width;
				constrained_max += column.max_width;
				constrained_count++;
			} else if(!column.is_merged)
			{
				auto_max += column.max_width;
				auto_count++;
			}
			sum_min += as_min[i];
			sum_percent += as_percent[i];
			sum_specified += as_specified[i];
			sum_max += as_max[i];
		}
		const auto mix = [&](const std::vector<pixel_t>& low, const std::vector<pixel_t>& high, pixel_t sum_low, pixel_t sum_high)
		{
			const pixel_t share = sum_high > sum_low ? (target - sum_low) / (sum_high - sum_low) : 0;
			for(size_t i = 0; i < count; i++) widths[i] = low[i] + (high[i] - low[i]) * share;
			return widths;
		};
		if(target <= sum_min) return as_min;
		if(target < sum_percent) return mix(as_min, as_percent, sum_min, sum_percent);
		if(target < sum_specified) return mix(as_percent, as_specified, sum_percent, sum_specified);
		if(target < sum_max) return mix(as_specified, as_max, sum_specified, sum_max);

		const pixel_t extra = target - sum_max;
		for(size_t i = 0; i < count; i++)
		{
			const auto& column = begin[i];
			widths[i] = as_max[i];
			if(auto_count)
			{
				if(!column.percent && !column.is_constrained && !column.is_merged)
					widths[i] += auto_max > 0 ? extra * column.max_width / auto_max : extra / (pixel_t) auto_count;
			} else if(constrained_count && grows_constrained)
			{
				if(!column.percent && column.is_constrained)
					widths[i] += constrained_max > 0 ? extra * column.max_width / constrained_max : extra / (pixel_t) constrained_count;
			} else if(percent_count)
			{
				if(column.percent)
					widths[i] += percents > 0 ? extra * *column.percent / percents : extra / (pixel_t) percent_count;
			}
		}
		return widths;
	}
}

void litehtml::table_grid::measure_columns(bool is_fixed_layout, bool is_quirks_mode, pixel_t spacing)
{
	for(auto& column : m_columns)
	{
		column.min_width = column.max_width = 0;
		column.percent.reset();
		column.percent_edges = 0;
		column.is_constrained = false;
		column.is_merged = !is_fixed_layout;
	}

	// Column elements
	size_t next = 0;
	for(const auto& el : m_column_elements)
	{
		const int span = column_span(*el);
		for(int i = 0; i < span && next < m_columns.size(); i++, next++)
		{
			auto& column = m_columns[next];
			const auto& width = el->css().get_width();
			if(width.is_predefined()) continue;
			column.is_merged = false;
			if(is_fixed(width))
			{
				column.max_width = width.val();
				column.is_constrained = true;
			} else if(!width.is_predefined() && width.val() > 0)
			{
				column.percent = width.val();
			}
		}
	}

	struct spanning_cell
	{
		int start;
		int span;
		cell_width width;
	};
	std::vector<spanning_cell> spanning;
	const int rows = is_fixed_layout ? std::min(1, m_rows_count) : m_rows_count;
	for(int row = 0; row < rows; row++)
	{
		for(int col = 0; col < m_cols_count; col++)
		{
			const auto* at = cell(col, row);
			if(!at->el) continue;
			auto& column = m_columns[col];
			column.is_merged = false;
			// The columns of a fixed table come first.
			if(is_fixed_layout && (column.is_constrained || column.percent)) continue;
			const cell_width width(*at->el, is_fixed_layout, is_quirks_mode);
			const int span = std::min(std::max(1, at->colspan), m_cols_count - col);
			if(span > 1)
			{
				spanning.push_back({col, span, width});
				continue;
			}
			if(column.is_constrained && !width.is_constrained)
			{
				column.max_width = std::max(column.max_width, width.min);
			} else if(!column.is_constrained && width.is_constrained)
			{
				column.max_width = std::max(width.max, column.min_width);
			} else
			{
				column.max_width = std::max(column.max_width, width.max);
			}
			column.min_width = std::max(column.min_width, width.min);
			column.max_width = std::max(column.max_width, column.min_width);
			column.is_constrained = column.is_constrained || width.is_constrained;
			if(width.percent) column.percent = std::max(column.percent.value_or(0), *width.percent);
			column.percent_edges = std::max(column.percent_edges, width.percent_edges);
		}
	}

	// Cells over several columns, the narrow ones first
	std::stable_sort(spanning.begin(), spanning.end(), [](const auto& a, const auto& b) { return a.span < b.span; });
	for(const auto& over : spanning)
	{
		auto* begin = m_columns.data() + over.start;
		auto* end = begin + over.span;
		pixel_t between = -spacing;
		for(auto* column = begin; column != end; column++)
		{
			if(!column->is_merged) between += spacing;
		}
		between = std::max((pixel_t) 0, between);
		if(over.width.percent)
		{
			float percents = 0;
			pixel_t others_max = 0;
			int others = 0;
			for(auto* column = begin; column != end; column++)
			{
				percents += column->percent.value_or(0);
				if(!column->percent && !column->is_merged)
				{
					others_max += column->max_width;
					others++;
				}
			}
			const float surplus = *over.width.percent - percents;
			if(surplus > 0 && others)
			{
				for(auto* column = begin; column != end; column++)
				{
					if(column->percent || column->is_merged) continue;
					column->percent = others_max > 0 ? surplus * column->max_width / others_max : surplus / (float) others;
				}
			}
		}
		if(is_fixed_layout)
		{
			if(over.width.is_constrained)
			{
				for(auto* column = begin; column != end; column++)
				{
					column->max_width = std::max((pixel_t) 0, over.width.max - between) / (pixel_t) over.span;
					column->is_constrained = true;
				}
			}
			continue;
		}
		const auto min_widths = share_out(std::max((pixel_t) 0, over.width.min - between), begin, end, true);
		for(int i = 0; i < over.span; i++)
		{
			begin[i].min_width = std::max(begin[i].min_width, min_widths[i]);
			begin[i].max_width = std::max(begin[i].max_width, begin[i].min_width);
		}
		const auto max_widths = share_out(std::max((pixel_t) 0, over.width.max - between), begin, end, over.width.is_constrained);
		for(int i = 0; i < over.span; i++)
		{
			begin[i].max_width = std::max(begin[i].max_width, max_widths[i]);
		}
	}

	// The columns of a fixed table look at their cells for a width only.
	for(auto& column : m_columns)
	{
		if(is_fixed_layout) column.min_width = column.is_constrained && !column.percent ? column.max_width : 0;
	}

	// Columns share at most the whole table. Those of a fixed table shrink evenly later.
	float percents = 0;
	for(auto& column : m_columns)
	{
		if(!column.percent || is_fixed_layout) continue;
		column.percent = std::max(0.f, std::min(*column.percent, 100.f - percents));
		percents += *column.percent;
	}
}

int litehtml::table_grid::spaced_columns() const
{
	return (int) std::count_if(m_columns.begin(), m_columns.end(), [](const auto& column) { return !column.is_merged; });
}

pixel_t litehtml::table_grid::min_columns_width() const
{
	pixel_t ret = 0;
	for(const auto& column : m_columns) ret += column.min_width;
	return ret;
}

pixel_t litehtml::table_grid::max_columns_width(bool with_percentages) const
{
	pixel_t ret = 0;
	pixel_t others = 0;
	float percents = 0;
	pixel_t from_percent = 0;
	for(const auto& column : m_columns)
	{
		ret += column.max_width;
		if(!column.percent)
		{
			others += column.max_width;
			continue;
		}
		percents += *column.percent;
		if(*column.percent > 0) from_percent = std::max(from_percent, column.max_width * 100 / *column.percent);
	}
	if(!with_percentages || percents <= 0) return ret;
	if(others > 0) from_percent = std::max(from_percent, percents < 100 ? others * 100 / (100 - percents) : widest);
	return std::min(widest, std::max(ret, from_percent));
}

void litehtml::table_grid::distribute_columns_width(pixel_t width, bool is_fixed_layout)
{
	if(m_columns.empty()) return;
	if(is_fixed_layout)
	{
		pixel_t sum = 0;
		pixel_t percent_sum = 0;
		pixel_t given_sum = 0;
		int autos = 0;
		for(auto& column : m_columns)
		{
			const bool is_auto = !column.percent && !column.is_constrained;
			column.width = column.percent ? width * *column.percent / 100 + column.percent_edges : is_auto ? 0 : column.max_width;
			sum += column.width;
			if(column.percent) percent_sum += column.width;
			else if(column.is_constrained) given_sum += column.width;
			if(!column.percent && !column.is_constrained) autos++;
		}
		if(sum > width && percent_sum > 0)
		{
			const pixel_t share = std::max((pixel_t) 0, percent_sum - (sum - width)) / percent_sum;
			for(auto& column : m_columns)
			{
				if(column.percent) column.width *= share;
			}
		} else if(autos)
		{
			const pixel_t extra = std::max((pixel_t) 0, width - sum) / (pixel_t) autos;
			for(auto& column : m_columns)
			{
				if(!column.percent && !column.is_constrained) column.width += extra;
			}
		} else if(given_sum > 0)
		{
			for(auto& column : m_columns)
			{
				if(!column.percent) column.width += (width - sum) * column.width / given_sum;
			}
		} else if(sum > 0 && sum != width)
		{
			for(auto& column : m_columns) column.width *= width / sum;
		}
		return;
	}
	const auto widths = share_out(width, m_columns.data(), m_columns.data() + m_columns.size(), true);
	for(size_t i = 0; i < widths.size(); i++) m_columns[i].width = widths[i];
}
